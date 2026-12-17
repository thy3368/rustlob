use common_entity::fsm_v3::Fsm;
use common_entity::{Entity, LogEntrySequencer};
use rust_decimal::Decimal;
use thiserror::Error;

use crate::account::coin::Coin;
use crate::account::symbol::Symbol;
use crate::common::PartyId;
use crate::entity::common::InlineId;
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HyperliquidPerpTrade {
    pub trade_id: InlineId,
    pub match_id: InlineId,
    pub asset: u32,
    pub symbol: InlineId,
    pub taker_order_id: u64,
    pub maker_order_id: u64,
    pub taker_account_id: common_entity::PartyId,
    pub maker_account_id: common_entity::PartyId,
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
        trade_id: InlineId,
        match_id: InlineId,
        asset: u32,
        symbol: InlineId,
        taker_order_id: u64,
        maker_order_id: u64,
        taker_account_id: common_entity::PartyId,
        maker_account_id: common_entity::PartyId,
        taker_side: OrderSide,
        price: u64,
        qty: u64,
        executed_at_ms: u64,
    ) -> Self {
        Self {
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
        arena: &common_entity::Bump,
        taker: &PerpPositionV3,
        maker: &PerpPositionV3,
    ) -> Result<HyperliquidPerpTradePositionSettlement, HyperliquidPerpTradeError> {
        let tu = self.taker_account_id;
        let mu = self.maker_account_id;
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
        let mut ta = taker.clone();

        let mut taker_event =
            common_entity::ReplayableDomainEventV7::slot(arena, PerpPositionV3::FIELD_COUNT);
        taker.transition_into(
            LogEntrySequencer::from_metadata(
                trade.trade_base.version,
                self.created_at,
                0,
                *taker.party_id(),
                PerpPositionV3Event::TradeFilled {
                    trade: trade.clone(),
                    logical_ts: self.created_at,
                    lsn: trade.trade_base.version,
                },
            ),
            &mut ta,
            &mut taker_event,
        )?;
        let maker_pnl_before = maker.realized_pnl();
        let mut ma = maker.clone();
        let mut maker_event =
            common_entity::ReplayableDomainEventV7::slot(arena, PerpPositionV3::FIELD_COUNT);
        maker.transition_into(
            LogEntrySequencer::from_metadata(
                trade.trade_base.version,
                self.created_at,
                0,
                *maker.party_id(),
                PerpPositionV3Event::TradeFilled {
                    lsn: trade.trade_base.version,
                    trade,
                    logical_ts: self.created_at,
                },
            ),
            &mut ma,
            &mut maker_event,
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
            reference_id: Some(self.match_id),
            taker_start_position: ts,
            maker_start_position: ms,
            taker_closed_pnl: Decimal::ZERO,
            maker_closed_pnl: Decimal::ZERO,
            liquidation: None,
        })
    }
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
impl HyperliquidPerpTrade {
    pub const FIELD_COUNT: u16 = 12;
    fn write_fields(
        &self,
        before: Option<&Self>,
        event: &mut common_entity::ReplayableDomainEventV7<&common_entity::Bump>,
    ) -> Result<(), common_entity::ReplayErrorV7> {
        if before.is_none_or(|old| old.trade_id != self.trade_id) {
            event.add_str(
                1,
                before.map(|old| old.trade_id.as_str()),
                Some(self.trade_id.as_str()),
            )?;
        }
        if before.is_none_or(|old| old.match_id != self.match_id) {
            event.add_str(
                2,
                before.map(|old| old.match_id.as_str()),
                Some(self.match_id.as_str()),
            )?;
        }
        if before.is_none_or(|old| old.asset != self.asset) {
            event.add_u32(3, before.map(|old| old.asset), Some(self.asset))?;
        }
        if before.is_none_or(|old| old.symbol != self.symbol) {
            event.add_str(
                4,
                before.map(|old| old.symbol.as_str()),
                Some(self.symbol.as_str()),
            )?;
        }
        if before.is_none_or(|old| old.taker_order_id != self.taker_order_id) {
            event.add_u64(
                5,
                before.map(|old| old.taker_order_id),
                Some(self.taker_order_id),
            )?;
        }
        if before.is_none_or(|old| old.maker_order_id != self.maker_order_id) {
            event.add_u64(
                6,
                before.map(|old| old.maker_order_id),
                Some(self.maker_order_id),
            )?;
        }
        if before.is_none_or(|old| old.taker_account_id != self.taker_account_id) {
            event.add_str(
                7,
                before.map(|old| old.taker_account_id.as_str()),
                Some(self.taker_account_id.as_str()),
            )?;
        }
        if before.is_none_or(|old| old.maker_account_id != self.maker_account_id) {
            event.add_str(
                8,
                before.map(|old| old.maker_account_id.as_str()),
                Some(self.maker_account_id.as_str()),
            )?;
        }
        if before.is_none_or(|old| old.taker_side != self.taker_side) {
            event.add_u32(
                9,
                before.map(|old| old.taker_side as u32),
                Some(self.taker_side as u32),
            )?;
        }
        if before.is_none_or(|old| old.price != self.price) {
            event.add_u64(10, before.map(|old| old.price), Some(self.price))?;
        }
        if before.is_none_or(|old| old.qty != self.qty) {
            event.add_u64(11, before.map(|old| old.qty), Some(self.qty))?;
        }
        if before.is_none_or(|old| old.created_at != self.created_at) {
            event.add_u64(12, before.map(|old| old.created_at), Some(self.created_at))?;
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
impl HyperliquidPerpTrade {
    pub fn partition(&self) -> u8 {
        0
    }
}
impl Entity for HyperliquidPerpTrade {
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

    fn owner_id(&self) -> common_entity::PartyId {
        self.taker_account_id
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
