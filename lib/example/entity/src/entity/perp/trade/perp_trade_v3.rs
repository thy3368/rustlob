use common_entity::fsm_v2::Fsm;
use common_entity::{
    AggregateRole, Entity, EntityError, EntityFieldChange, EntityMutationModel, FourColorArchetype,
    ReplayableDomainEvent, TrackDiff,
};
use rust_decimal::Decimal;
use thiserror::Error;

use crate::entity::common::common_trade::TradeBase;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerpTradeKind {
    Normal,
    Liquidation,
    InsuranceFundTransfer,
    Adl,
}

/// 永续成交的结算生命周期。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerpTradeV3State {
    Unsettled,
    Settled,
}

/// 永续成交生命周期事件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerpTradeV3Event {
    Settle {
        taker_start_position: Decimal,
        maker_start_position: Decimal,
        taker_closed_pnl: Decimal,
        maker_closed_pnl: Decimal,
        timestamp: u64,
        lsn: u64,
    },
}

/// 永续成交结算产生的稳定业务事实。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerpTradeV3Output {
    Settled {
        taker_closed_pnl: Decimal,
        maker_closed_pnl: Decimal,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PerpTradeV3Error {
    #[error("replay projection failed: {0}")]
    Replay(#[from] EntityError),
    #[error("trade was already settled")]
    AlreadySettled,
    #[error("trade facts are invalid")]
    InvalidTrade,
    #[error("settlement timestamp precedes a trade timestamp")]
    TimestampRegression,
    #[error("stale lsn {incoming_lsn}; current lsn is {current_lsn}")]
    StaleLsn { incoming_lsn: u64, current_lsn: u64 },
}

/// 永续成交；结算版本直接采用 command LSN，而不是成交本地版本加一。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PerpTradeV3 {
    pub replay_events: Vec<ReplayableDomainEvent>,
    pub trade_base: TradeBase,

    pub state: PerpTradeV3State,

    pub kind: PerpTradeKind,
    pub reference_id: Option<String>,

    pub taker_start_position: Decimal,

    pub maker_start_position: Decimal,

    /// 本次平仓实现盈亏（费前，开仓为 0）
    pub taker_closed_pnl: Decimal,
    /// 本次平仓实现盈亏（费前，开仓为 0）
    pub maker_closed_pnl: Decimal,
    // ── 上下文 ──
    // pub margin_mode: MarginMode,
    pub liquidation: Option<LiqMarker>, // 强平标记
}

impl PerpTradeV3 {
    fn transition_working(
        &mut self,
        lsn: u64,
        logical_ts: u64,
        event: PerpTradeV3Event,
    ) -> Result<(PerpTradeV3State, PerpTradeV3Output), PerpTradeV3Error> {
        if self.state == PerpTradeV3State::Settled {
            return Err(PerpTradeV3Error::AlreadySettled);
        }
        let base = &self.trade_base;
        if base.price <= Decimal::ZERO
            || base.size <= Decimal::ZERO
            || base.taker_fee < Decimal::ZERO
            || base.maker_fee < Decimal::ZERO
        {
            return Err(PerpTradeV3Error::InvalidTrade);
        }

        match event {
            PerpTradeV3Event::Settle {
                taker_start_position,
                maker_start_position,
                taker_closed_pnl,
                maker_closed_pnl,
                timestamp: _,
                lsn: _,
            } => {
                let timestamp = logical_ts;
                if timestamp < base.created_at || timestamp < base.updated_at {
                    return Err(PerpTradeV3Error::TimestampRegression);
                }
                if lsn < base.version {
                    return Err(PerpTradeV3Error::StaleLsn {
                        incoming_lsn: lsn,
                        current_lsn: base.version,
                    });
                }

                self.taker_start_position = taker_start_position;
                self.maker_start_position = maker_start_position;
                self.taker_closed_pnl = taker_closed_pnl;
                self.maker_closed_pnl = maker_closed_pnl;
                self.trade_base.updated_at = timestamp;
                self.trade_base.version = lsn;
                self.state = PerpTradeV3State::Settled;
                Ok((
                    self.state,
                    PerpTradeV3Output::Settled {
                        taker_closed_pnl,
                        maker_closed_pnl,
                    },
                ))
            }
        }
    }
}

impl Fsm for PerpTradeV3 {
    type Command = PerpTradeV3Event;
    type Error = PerpTradeV3Error;

    fn derive_transition_into(
        &self,
        metadata: &common_entity::LogEntryMetadata,
        event: Self::Command,
        after: &mut Self,
    ) -> Result<(), Self::Error> {
        let lsn = metadata.lsn();
        let logical_ts = metadata.logical_ts();
        after.clone_from(self);
        after.transition_working(lsn, logical_ts, event)?;
        Ok(())
    }

    fn event_type(command: &Self::Command) -> u8 {
        1
    }
}

impl TrackDiff for PerpTradeV3 {
    const MAX_FIELD_CHANGES: usize = 16;

    fn created_field_changes(&self) -> Vec<EntityFieldChange> {
        trade_values(self)
            .into_iter()
            .map(|(name, value)| EntityFieldChange::new(name, "", value))
            .collect()
    }

    fn diff(&self, other: &Self) -> Vec<EntityFieldChange> {
        trade_values(self)
            .into_iter()
            .zip(trade_values(other))
            .filter(|((_, before), (_, after))| before != after)
            .map(|((name, before), (_, after))| EntityFieldChange::new(name, before, after))
            .collect()
    }
    fn track_update_event_from_into(
        &self,
        old: &Self,
        metadata: &common_entity::LogEntryMetadata,
        event: &mut common_entity::ReplayableDomainEvent,
    ) -> Result<(), common_entity::EntityError> {
        common_entity::prepare_update_event(self, old, metadata, event)?;
        let changes = &mut event.field_changes;
        let before = &old.trade_base;
        let after = &self.trade_base;
        common_entity::push_replay_display_change(
            changes,
            "symbol",
            &before.symbol.id(),
            &after.symbol.id(),
            0,
        );
        common_entity::push_replay_display_change(
            changes,
            "taker_party",
            &before.taker_party,
            &after.taker_party,
            0,
        );
        common_entity::push_replay_display_change(
            changes,
            "maker_party",
            &before.maker_party,
            &after.maker_party,
            0,
        );
        common_entity::push_replay_display_change(changes, "price", &before.price, &after.price, 0);
        common_entity::push_replay_display_change(changes, "size", &before.size, &after.size, 0);
        common_entity::push_replay_display_change(
            changes,
            "taker_fee",
            &before.taker_fee,
            &after.taker_fee,
            0,
        );
        common_entity::push_replay_display_change(
            changes,
            "maker_fee",
            &before.maker_fee,
            &after.maker_fee,
            0,
        );
        common_entity::push_replay_debug_change(changes, "kind", &old.kind, &self.kind, 0);
        common_entity::push_replay_debug_change(changes, "state", &old.state, &self.state, 0);
        common_entity::push_replay_display_change(
            changes,
            "taker_start_position",
            &old.taker_start_position,
            &self.taker_start_position,
            0,
        );
        common_entity::push_replay_display_change(
            changes,
            "maker_start_position",
            &old.maker_start_position,
            &self.maker_start_position,
            0,
        );
        common_entity::push_replay_display_change(
            changes,
            "taker_closed_pnl",
            &old.taker_closed_pnl,
            &self.taker_closed_pnl,
            0,
        );
        common_entity::push_replay_display_change(
            changes,
            "maker_closed_pnl",
            &old.maker_closed_pnl,
            &self.maker_closed_pnl,
            0,
        );
        common_entity::push_replay_display_change(
            changes,
            "created_at",
            &before.created_at,
            &after.created_at,
            1,
        );
        common_entity::push_replay_display_change(
            changes,
            "updated_at",
            &before.updated_at,
            &after.updated_at,
            1,
        );
        common_entity::push_replay_display_change(
            changes,
            "version",
            &before.version,
            &after.version,
            1,
        );
        common_entity::finish_update_event::<Self>(event)
    }
}

fn trade_values(trade: &PerpTradeV3) -> Vec<(&'static str, String)> {
    let base = &trade.trade_base;
    vec![
        ("symbol", base.symbol.id().to_string()),
        ("taker_party", base.taker_party.0.to_string()),
        ("maker_party", base.maker_party.0.to_string()),
        ("price", base.price.to_string()),
        ("size", base.size.to_string()),
        ("taker_fee", base.taker_fee.to_string()),
        ("maker_fee", base.maker_fee.to_string()),
        ("kind", format!("{:?}", trade.kind)),
        ("state", format!("{:?}", trade.state)),
        (
            "taker_start_position",
            trade.taker_start_position.to_string(),
        ),
        (
            "maker_start_position",
            trade.maker_start_position.to_string(),
        ),
        ("taker_closed_pnl", trade.taker_closed_pnl.to_string()),
        ("maker_closed_pnl", trade.maker_closed_pnl.to_string()),
        ("created_at", base.created_at.to_string()),
        ("updated_at", base.updated_at.to_string()),
        ("version", base.version.to_string()),
    ]
}

impl PerpTradeV3 {
    pub fn partition(&self) -> u8 {
        (self.trade_base.trade_id % 256) as u8
    }
}

impl Entity for PerpTradeV3 {
    fn append_event(&mut self, event: ReplayableDomainEvent) {
        self.replay_events.push(event);
    }
    fn replay_events(&self) -> &[ReplayableDomainEvent] {
        &self.replay_events
    }
    fn clear_replay_events(&mut self) {
        self.replay_events.clear();
    }
    fn reserve_replay_events(&mut self, additional: usize) {
        self.replay_events.reserve(additional);
    }
    fn entity_id(&self) -> u64 {
        self.trade_base.trade_id
    }

    fn is_derived() -> bool {
        false
    }

    fn entity_type() -> u8 {
        10
    }

    fn lsn(&self) -> u64 {
        self.trade_base.version
    }

    fn four_color_archetype() -> FourColorArchetype {
        FourColorArchetype::MomentInterval
    }

    fn mutation_model() -> EntityMutationModel {
        EntityMutationModel::VersionedMutable
    }

    fn aggregate_role() -> AggregateRole {
        AggregateRole::AggregateRoot
    }

    fn replay_field_type(field_name: &str) -> u8 {
        match field_name {
            "price"
            | "size"
            | "taker_fee"
            | "maker_fee"
            | "taker_start_position"
            | "maker_start_position"
            | "taker_closed_pnl"
            | "maker_closed_pnl"
            | "version" => 1,
            _ => 0,
        }
    }

    fn owner_id(&self) -> String {
        todo!()
    }

    fn op_id(&self) -> String {
        todo!()
    }

    fn created_at(&self) -> u64 {
        todo!()
    }

    fn updated_at(&self) -> u64 {
        todo!()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiqMarker {
    pub method: LiqMethod, // Market / Backstop
    pub mark_px: Decimal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiqMethod {
    Market,
    Backstop, // HLP 的 liquidator vault 接盘
}
