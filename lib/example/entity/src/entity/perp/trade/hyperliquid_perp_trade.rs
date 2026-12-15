use common_entity::fsm_v2::Fsm;
use common_entity::{
    Entity, EntityFieldChange, LogEntrySequencer, ReplayableDomainEvent, TrackDiff,
};
use rust_decimal::Decimal;
use thiserror::Error;

use crate::account::coin::Coin;
use crate::account::symbol::Symbol;
use crate::common::PartyId;
use crate::perp::trade::perp_position_v3::{
    PerpPositionV3, PerpPositionV3Error, PerpPositionV3Event,
};
use crate::perp::trade::perp_trade_v3::{PerpTradeKind, PerpTradeV3};
use crate::{OrderSide, TradeBase};

const HYPERLIQUID_PERP_TRADE_ENTITY_TYPE: u8 = 10;
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum HyperliquidPerpTradeError {
    #[error("invalid account id")]
    InvalidAccountId,
    #[error("invalid symbol")]
    InvalidSymbol,
    #[error("invalid trade")]
    InvalidTrade,
    #[error(transparent)]
    Position(#[from] PerpPositionV3Error),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HyperliquidPerpTrade {
    replay_events: Vec<ReplayableDomainEvent>,
    pub trade_id: String,
    pub match_id: String,
    pub asset: u32,
    pub symbol: String,
    pub taker_order_id: u64,
    pub maker_order_id: u64,
    pub taker_account_id: String,
    pub maker_account_id: String,
    pub taker_side: OrderSide,
    pub price: u64,
    pub qty: u64,
    pub created_at: u64,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HyperliquidPerpTradePositionSettlement {
    pub taker_position_after: PerpPositionV3,
    pub maker_position_after: PerpPositionV3,
    pub taker_realized_pnl: Decimal,
    pub maker_realized_pnl: Decimal,
}
impl HyperliquidPerpTrade {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        trade_id: String,
        match_id: String,
        asset: u32,
        symbol: String,
        taker_order_id: u64,
        maker_order_id: u64,
        taker_account_id: String,
        maker_account_id: String,
        taker_side: OrderSide,
        price: u64,
        qty: u64,
        executed_at_ms: u64,
    ) -> Self {
        Self {
            replay_events: Vec::new(),
            trade_id,
            match_id,
            asset,
            symbol,
            taker_order_id,
            maker_order_id,
            taker_account_id,
            maker_account_id,
            taker_side,
            price,
            qty,
            created_at: executed_at_ms,
        }
    }
    pub fn notional_quote(&self) -> Option<u64> {
        self.price.checked_mul(self.qty)
    }
    pub fn settle_into_positions(
        &self,
        taker: &PerpPositionV3,
        maker: &PerpPositionV3,
    ) -> Result<HyperliquidPerpTradePositionSettlement, HyperliquidPerpTradeError> {
        let tu = parse_user(&self.taker_account_id)?;
        let mu = parse_user(&self.maker_account_id)?;
        let base = parse_coin(&self.symbol)?;
        if taker.party_id() != &tu
            || maker.party_id() != &mu
            || taker.coin() != base
            || maker.coin() != base
        {
            return Err(PerpPositionV3Error::InvalidState.into());
        }
        let trade = self.trade(tu, mu, base, taker.signed_size(), maker.signed_size())?;
        let taker_pnl_before = taker.realized_pnl();
        let (mut ta, taker_event) = taker.prepare_transition_buffers();
        taker.transition_into(
            LogEntrySequencer::from_metadata(
                trade.trade_base.version,
                self.created_at,
                0,
                taker.party_id().to_string(),
                PerpPositionV3Event::TradeFilled {
                    trade: trade.clone(),
                    logical_ts: self.created_at,
                    lsn: trade.trade_base.version,
                },
            ),
            &mut ta,
            taker_event,
        )?;
        let maker_pnl_before = maker.realized_pnl();
        let (mut ma, maker_event) = maker.prepare_transition_buffers();
        maker.transition_into(
            LogEntrySequencer::from_metadata(
                trade.trade_base.version,
                self.created_at,
                0,
                maker.party_id().to_string(),
                PerpPositionV3Event::TradeFilled {
                    lsn: trade.trade_base.version,
                    trade,
                    logical_ts: self.created_at,
                },
            ),
            &mut ma,
            maker_event,
        )?;
        let taker_realized_pnl = ta.realized_pnl() - taker_pnl_before;
        let maker_realized_pnl = ma.realized_pnl() - maker_pnl_before;
        Ok(HyperliquidPerpTradePositionSettlement {
            taker_position_after: ta,
            maker_position_after: ma,
            taker_realized_pnl,
            maker_realized_pnl,
        })
    }
    fn trade(
        &self,
        tu: PartyId,
        mu: PartyId,
        base: Coin,
        ts: Decimal,
        ms: Decimal,
    ) -> Result<PerpTradeV3, HyperliquidPerpTradeError> {
        Ok(PerpTradeV3 {
            replay_events: Vec::new(),
            trade_base: TradeBase {
                trade_id: self
                    .trade_id
                    .parse()
                    .map_err(|_| HyperliquidPerpTradeError::InvalidTrade)?,
                symbol: Symbol::new(self.asset, base, Coin::USDC),
                taker_party: tu,
                maker_party: mu,
                taker_order_id: self.taker_order_id,
                maker_order_id: self.maker_order_id,
                taker_side: self.taker_side,
                price: Decimal::from(self.price),
                size: Decimal::from(self.qty),
                taker_fee: Decimal::ZERO,
                maker_fee: Decimal::ZERO,
                created_at: self.created_at,
                updated_at: self.created_at,
                version: 0,
            },
            state: crate::entity::PerpTradeV3State::Unsettled,
            kind: PerpTradeKind::Normal,
            reference_id: Some(self.match_id.clone()),
            taker_start_position: ts,
            maker_start_position: ms,
            taker_closed_pnl: Decimal::ZERO,
            maker_closed_pnl: Decimal::ZERO,
            liquidation: None,
        })
    }
}
fn parse_user(s: &str) -> Result<PartyId, HyperliquidPerpTradeError> {
    s.parse()
        .map(PartyId)
        .map_err(|_| HyperliquidPerpTradeError::InvalidAccountId)
}
fn parse_coin(s: &str) -> Result<Coin, HyperliquidPerpTradeError> {
    match s
        .split('/')
        .next()
        .unwrap_or(s)
        .split('-')
        .next()
        .unwrap_or(s)
    {
        "BTC" => Ok(Coin::BTC),
        "ETH" => Ok(Coin::ETH),
        "SOL" => Ok(Coin::SOL),
        _ => Err(HyperliquidPerpTradeError::InvalidSymbol),
    }
}
impl TrackDiff for HyperliquidPerpTrade {
    const MAX_FIELD_CHANGES: usize = 0;

    fn created_field_changes(&self) -> Vec<EntityFieldChange> {
        Vec::new()
    }
    fn diff(&self, _: &Self) -> Vec<EntityFieldChange> {
        Vec::new()
    }
    fn track_update_event_from_into(
        &self,
        old: &Self,
        metadata: &common_entity::LogEntryMetadata,
        event: &mut common_entity::ReplayableDomainEvent,
    ) -> Result<(), common_entity::EntityError> {
        common_entity::project_update_event_from_diff(self, old, metadata, event)
    }
}
impl HyperliquidPerpTrade {
    pub fn partition(&self) -> u8 {
        0
    }
}
impl Entity for HyperliquidPerpTrade {
    fn append_event(&mut self, event: ReplayableDomainEvent) {
        self.replay_events.push(event);
    }
    fn replay_events(&self) -> &[ReplayableDomainEvent] {
        &self.replay_events
    }
    fn clear_replay_events(&mut self) {
        self.replay_events.clear();
    }
    fn entity_id(&self) -> u64 {
        common_entity::stable_string_entity_id(&self.trade_id)
    }
    fn is_derived() -> bool {
        false
    }
    fn entity_type() -> u8 {
        HYPERLIQUID_PERP_TRADE_ENTITY_TYPE
    }
    fn lsn(&self) -> u64 {
        1
    }
    fn replay_field_type(_: &str) -> u8 {
        0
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
