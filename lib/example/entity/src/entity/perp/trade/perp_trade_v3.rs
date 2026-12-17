use common_entity::{AggregateRole, Entity, EntityError, EntityMutationModel, FourColorArchetype};
use rust_decimal::Decimal;
use thiserror::Error;

use crate::entity::common::InlineId;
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
#[derive(Debug, Clone, PartialEq, Eq)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PerpTradeV3 {
    pub trade_base: TradeBase,

    pub state: PerpTradeV3State,

    pub kind: PerpTradeKind,
    pub reference_id: Option<InlineId>,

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

impl common_entity::fsm_v3::FsmKernel for PerpTradeV3 {
    const MAX_FIELD_CHANGES: usize = Self::FIELD_COUNT as usize;
    fn write_changes(
        &self,
        after: &Self,
        event: &mut common_entity::ReplayableDomainEventV7<&common_entity::Bump>,
    ) -> Result<(), common_entity::ReplayErrorV7> {
        after.write_fields(Some(self), event)
    }

    type Command = PerpTradeV3Event;
    type Error = PerpTradeV3Error;

    fn derive_transition_into_unchecked(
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

impl PerpTradeV3 {
    pub const FIELD_COUNT: u16 = 21;
    fn write_fields(
        &self,
        before: Option<&Self>,
        event: &mut common_entity::ReplayableDomainEventV7<&common_entity::Bump>,
    ) -> Result<(), common_entity::ReplayErrorV7> {
        if before.is_none_or(|old| old.trade_base.trade_id != self.trade_base.trade_id) {
            event.add_u64(
                1,
                before.map(|old| old.trade_base.trade_id),
                Some(self.trade_base.trade_id),
            )?;
        }
        if before.is_none_or(|old| old.trade_base.symbol != self.trade_base.symbol) {
            event.add_u32(
                2,
                before.map(|old| old.trade_base.symbol.id()),
                Some(self.trade_base.symbol.id()),
            )?;
        }
        if before.is_none_or(|old| old.trade_base.taker_party != self.trade_base.taker_party) {
            event.add_str(
                3,
                before.map(|old| old.trade_base.taker_party.as_str()),
                Some(self.trade_base.taker_party.as_str()),
            )?;
        }
        if before.is_none_or(|old| old.trade_base.maker_party != self.trade_base.maker_party) {
            event.add_str(
                4,
                before.map(|old| old.trade_base.maker_party.as_str()),
                Some(self.trade_base.maker_party.as_str()),
            )?;
        }
        if before.is_none_or(|old| old.trade_base.taker_order_id != self.trade_base.taker_order_id)
        {
            event.add_u64(
                5,
                before.map(|old| old.trade_base.taker_order_id),
                Some(self.trade_base.taker_order_id),
            )?;
        }
        if before.is_none_or(|old| old.trade_base.maker_order_id != self.trade_base.maker_order_id)
        {
            event.add_u64(
                6,
                before.map(|old| old.trade_base.maker_order_id),
                Some(self.trade_base.maker_order_id),
            )?;
        }
        if before.is_none_or(|old| old.trade_base.taker_side != self.trade_base.taker_side) {
            event.add_u32(
                7,
                before.map(|old| old.trade_base.taker_side as u32),
                Some(self.trade_base.taker_side as u32),
            )?;
        }
        if before.is_none_or(|old| old.trade_base.price != self.trade_base.price) {
            event.add_u128(
                8,
                before.map(|old| u128::from_le_bytes(old.trade_base.price.serialize())),
                Some(u128::from_le_bytes(self.trade_base.price.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.trade_base.size != self.trade_base.size) {
            event.add_u128(
                9,
                before.map(|old| u128::from_le_bytes(old.trade_base.size.serialize())),
                Some(u128::from_le_bytes(self.trade_base.size.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.trade_base.taker_fee != self.trade_base.taker_fee) {
            event.add_u128(
                10,
                before.map(|old| u128::from_le_bytes(old.trade_base.taker_fee.serialize())),
                Some(u128::from_le_bytes(self.trade_base.taker_fee.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.trade_base.maker_fee != self.trade_base.maker_fee) {
            event.add_u128(
                11,
                before.map(|old| u128::from_le_bytes(old.trade_base.maker_fee.serialize())),
                Some(u128::from_le_bytes(self.trade_base.maker_fee.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.trade_base.created_at != self.trade_base.created_at) {
            event.add_u64(
                12,
                before.map(|old| old.trade_base.created_at),
                Some(self.trade_base.created_at),
            )?;
        }
        if before.is_none_or(|old| old.trade_base.updated_at != self.trade_base.updated_at) {
            event.add_u64(
                13,
                before.map(|old| old.trade_base.updated_at),
                Some(self.trade_base.updated_at),
            )?;
        }
        if before.is_none_or(|old| old.trade_base.version != self.trade_base.version) {
            event.add_u64(
                14,
                before.map(|old| old.trade_base.version),
                Some(self.trade_base.version),
            )?;
        }
        if before.is_none_or(|old| old.state != self.state) {
            event.add_u32(
                15,
                before.map(|old| old.state as u32),
                Some(self.state as u32),
            )?;
        }
        if before.is_none_or(|old| old.kind != self.kind) {
            event.add_u32(
                16,
                before.map(|old| old.kind as u32),
                Some(self.kind as u32),
            )?;
        }
        if before.is_none_or(|old| old.reference_id != self.reference_id) {
            event.add_str(
                17,
                before.and_then(|old| old.reference_id.as_ref().map(|value| value.as_str())),
                self.reference_id.as_ref().map(|value| value.as_str()),
            )?;
        }
        if before.is_none_or(|old| old.taker_start_position != self.taker_start_position) {
            event.add_u128(
                18,
                before.map(|old| u128::from_le_bytes(old.taker_start_position.serialize())),
                Some(u128::from_le_bytes(self.taker_start_position.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.maker_start_position != self.maker_start_position) {
            event.add_u128(
                19,
                before.map(|old| u128::from_le_bytes(old.maker_start_position.serialize())),
                Some(u128::from_le_bytes(self.maker_start_position.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.taker_closed_pnl != self.taker_closed_pnl) {
            event.add_u128(
                20,
                before.map(|old| u128::from_le_bytes(old.taker_closed_pnl.serialize())),
                Some(u128::from_le_bytes(self.taker_closed_pnl.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.maker_closed_pnl != self.maker_closed_pnl) {
            event.add_u128(
                21,
                before.map(|old| u128::from_le_bytes(old.maker_closed_pnl.serialize())),
                Some(u128::from_le_bytes(self.maker_closed_pnl.serialize())),
            )?;
        }

        Ok(())
    }
    pub fn create_event<'a>(
        &self,
        arena: &'a common_entity::Bump,
        metadata: &common_entity::LogEntryMetadata,
    ) -> Result<
        common_entity::ReplayableDomainEventV7<&'a common_entity::Bump>,
        common_entity::EntityError,
    > {
        let mut event = common_entity::ReplayableDomainEventV7::slot(arena, Self::FIELD_COUNT);
        event.reset_header(self, metadata, common_entity::EntityChangeTypeV7::Created);
        self.write_fields(None, &mut event)?;
        Ok(event)
    }
    pub fn write_update(
        &self,
        before: &Self,
        metadata: &common_entity::LogEntryMetadata,
        event: &mut common_entity::ReplayableDomainEventV7<&common_entity::Bump>,
    ) -> Result<(), common_entity::EntityError> {
        if common_entity::Entity::entity_id(self) != common_entity::Entity::entity_id(before) {
            return Err(common_entity::EntityError::Static("entity ID mismatch"));
        }
        event.reset_header(before, metadata, common_entity::EntityChangeTypeV7::Updated);
        self.write_fields(Some(before), event)?;
        if event.field_change_count() == 0 {
            return Err(common_entity::EntityError::NoChangesDetected);
        }
        Ok(())
    }
    pub fn update_event<'a>(
        &self,
        arena: &'a common_entity::Bump,
        before: &Self,
        metadata: &common_entity::LogEntryMetadata,
    ) -> Result<
        common_entity::ReplayableDomainEventV7<&'a common_entity::Bump>,
        common_entity::EntityError,
    > {
        let mut event = common_entity::ReplayableDomainEventV7::slot(arena, Self::FIELD_COUNT);
        self.write_update(before, metadata, &mut event)?;
        Ok(event)
    }
}

impl PerpTradeV3 {
    pub fn partition(&self) -> u8 {
        (self.trade_base.trade_id % 256) as u8
    }
}

impl Entity for PerpTradeV3 {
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

    fn owner_id(&self) -> common_entity::PartyId {
        self.trade_base.taker_party
    }

    fn op_id(&self) -> common_entity::PartyId {
        self.owner_id()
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

impl From<common_entity::ReplayErrorV7> for PerpTradeV3Error {
    fn from(e: common_entity::ReplayErrorV7) -> Self {
        common_entity::EntityError::from(e).into()
    }
}
