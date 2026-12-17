use common_entity::{AggregateRole, Entity, EntityError, EntityMutationModel, FourColorArchetype};
use rust_decimal::Decimal;
use thiserror::Error;

use crate::OrderSide;
use crate::entity::common::common_trade::TradeBase;

/// 一笔现货成交在买卖双方的结算金额。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpotTradeSettlementAmounts {
    pub base_amount: Decimal,
    pub buyer_quote_payment: Decimal,
    pub seller_quote_receipt: Decimal,
}

/// 现货成交结算金额派生错误。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum SpotTradeSettlementError {
    #[error("trade price and size must be greater than zero")]
    InvalidTradeAmount,
    #[error("trade fees must not be negative")]
    InvalidFee,
    #[error("trade amount arithmetic overflow")]
    ArithmeticOverflow,
    #[error("seller fee exceeds quote proceeds")]
    SellerFeeExceedsProceeds,
}

/// 现货成交的结算生命周期状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpotTradeSettlementStatus {
    Unsettled,
    Settled,
}

/// 现货成交支持的生命周期命令。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpotTradeV3Command {
    Settle,
}

/// 现货成交状态迁移错误。
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SpotTradeStateError {
    #[error("replay projection failed: {0}")]
    Replay(#[from] EntityError),
    #[error("spot trade settlement was already completed")]
    AlreadySettled,
    #[error("stale lsn {incoming_lsn}; current lsn is {current_lsn}")]
    StaleLsn { incoming_lsn: u64, current_lsn: u64 },
}

/// 现货成交；结算版本直接采用 command LSN，可从较早版本跳号。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpotTradeV3 {
    pub comon_trade: TradeBase,
    pub settlement_status: SpotTradeSettlementStatus,
    pub lsn: u64,
    pub command_index: u32,
}

impl SpotTradeV3 {
    pub const FIELD_COUNT: u16 = 15;
    fn write_fields(
        &self,
        before: Option<&Self>,
        event: &mut common_entity::ReplayableDomainEventV7<&common_entity::Bump>,
    ) -> Result<(), common_entity::ReplayErrorV7> {
        if before.is_none_or(|old| old.comon_trade.trade_id != self.comon_trade.trade_id) {
            event.add_u64(
                1,
                before.map(|old| old.comon_trade.trade_id),
                Some(self.comon_trade.trade_id),
            )?;
        }
        if before.is_none_or(|old| old.comon_trade.symbol != self.comon_trade.symbol) {
            event.add_u32(
                2,
                before.map(|old| old.comon_trade.symbol.id()),
                Some(self.comon_trade.symbol.id()),
            )?;
        }
        if before.is_none_or(|old| old.comon_trade.taker_party != self.comon_trade.taker_party) {
            event.add_str(
                3,
                before.map(|old| old.comon_trade.taker_party.as_str()),
                Some(self.comon_trade.taker_party.as_str()),
            )?;
        }
        if before.is_none_or(|old| old.comon_trade.maker_party != self.comon_trade.maker_party) {
            event.add_str(
                4,
                before.map(|old| old.comon_trade.maker_party.as_str()),
                Some(self.comon_trade.maker_party.as_str()),
            )?;
        }
        if before
            .is_none_or(|old| old.comon_trade.taker_order_id != self.comon_trade.taker_order_id)
        {
            event.add_u64(
                5,
                before.map(|old| old.comon_trade.taker_order_id),
                Some(self.comon_trade.taker_order_id),
            )?;
        }
        if before
            .is_none_or(|old| old.comon_trade.maker_order_id != self.comon_trade.maker_order_id)
        {
            event.add_u64(
                6,
                before.map(|old| old.comon_trade.maker_order_id),
                Some(self.comon_trade.maker_order_id),
            )?;
        }
        if before.is_none_or(|old| old.comon_trade.taker_side != self.comon_trade.taker_side) {
            event.add_u32(
                7,
                before.map(|old| old.comon_trade.taker_side as u32),
                Some(self.comon_trade.taker_side as u32),
            )?;
        }
        if before.is_none_or(|old| old.comon_trade.price != self.comon_trade.price) {
            event.add_u128(
                8,
                before.map(|old| u128::from_le_bytes(old.comon_trade.price.serialize())),
                Some(u128::from_le_bytes(self.comon_trade.price.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.comon_trade.size != self.comon_trade.size) {
            event.add_u128(
                9,
                before.map(|old| u128::from_le_bytes(old.comon_trade.size.serialize())),
                Some(u128::from_le_bytes(self.comon_trade.size.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.comon_trade.taker_fee != self.comon_trade.taker_fee) {
            event.add_u128(
                10,
                before.map(|old| u128::from_le_bytes(old.comon_trade.taker_fee.serialize())),
                Some(u128::from_le_bytes(self.comon_trade.taker_fee.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.comon_trade.maker_fee != self.comon_trade.maker_fee) {
            event.add_u128(
                11,
                before.map(|old| u128::from_le_bytes(old.comon_trade.maker_fee.serialize())),
                Some(u128::from_le_bytes(self.comon_trade.maker_fee.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.comon_trade.created_at != self.comon_trade.created_at) {
            event.add_u64(
                12,
                before.map(|old| old.comon_trade.created_at),
                Some(self.comon_trade.created_at),
            )?;
        }
        if before.is_none_or(|old| old.comon_trade.updated_at != self.comon_trade.updated_at) {
            event.add_u64(
                13,
                before.map(|old| old.comon_trade.updated_at),
                Some(self.comon_trade.updated_at),
            )?;
        }
        if before.is_none_or(|old| old.comon_trade.version != self.comon_trade.version) {
            event.add_u64(
                14,
                before.map(|old| old.comon_trade.version),
                Some(self.comon_trade.version),
            )?;
        }
        if before.is_none_or(|old| old.settlement_status != self.settlement_status) {
            event.add_u32(
                15,
                before.map(|old| old.settlement_status as u32),
                Some(self.settlement_status as u32),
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

impl Entity for SpotTradeV3 {
    fn entity_id(&self) -> u64 {
        self.comon_trade.trade_id
    }
    fn is_derived() -> bool {
        false
    }
    fn entity_type() -> u8 {
        13
    }
    fn lsn(&self) -> u64 {
        self.lsn
    }
    fn command_index(&self) -> u32 {
        self.command_index
    }
    fn four_color_archetype() -> FourColorArchetype {
        FourColorArchetype::MomentInterval
    }
    fn mutation_model() -> EntityMutationModel {
        EntityMutationModel::AppendOnlyRecord
    }
    fn aggregate_role() -> AggregateRole {
        AggregateRole::AggregateRoot
    }

    fn owner_id(&self) -> common_entity::PartyId {
        self.comon_trade.taker_party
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

impl SpotTradeV3 {
    pub fn partition(&self) -> u8 {
        self.comon_trade.symbol.base.index() as u8
    }
}

impl SpotTradeV3 {
    /// 派生本笔成交的买方支付、卖方所得和 base 交付金额。
    ///
    /// 费用均以 quote 计价；买方支付本金加买方费用，卖方所得为本金减卖方费用。
    /// 账户余额的实际变更由 settlement use case 编排。
    pub fn settlement_amounts(
        &self,
    ) -> Result<SpotTradeSettlementAmounts, SpotTradeSettlementError> {
        let trade = &self.comon_trade;
        if trade.price <= Decimal::ZERO || trade.size <= Decimal::ZERO {
            return Err(SpotTradeSettlementError::InvalidTradeAmount);
        }
        if trade.taker_fee < Decimal::ZERO || trade.maker_fee < Decimal::ZERO {
            return Err(SpotTradeSettlementError::InvalidFee);
        }

        let quote_notional = trade
            .price
            .checked_mul(trade.size)
            .ok_or(SpotTradeSettlementError::ArithmeticOverflow)?;
        let (buyer_fee, seller_fee) = match trade.taker_side {
            OrderSide::Buy => (trade.taker_fee, trade.maker_fee),
            OrderSide::Sell => (trade.maker_fee, trade.taker_fee),
        };
        if seller_fee > quote_notional {
            return Err(SpotTradeSettlementError::SellerFeeExceedsProceeds);
        }
        let buyer_quote_payment = quote_notional
            .checked_add(buyer_fee)
            .ok_or(SpotTradeSettlementError::ArithmeticOverflow)?;
        let seller_quote_receipt = quote_notional
            .checked_sub(seller_fee)
            .ok_or(SpotTradeSettlementError::SellerFeeExceedsProceeds)?;

        Ok(SpotTradeSettlementAmounts {
            base_amount: trade.size,
            buyer_quote_payment,
            seller_quote_receipt,
        })
    }

    /// Compatibility alias for callers expressing the operation as settlement.
    pub fn settle_amounts(&self) -> Result<SpotTradeSettlementAmounts, SpotTradeSettlementError> {
        self.settlement_amounts()
    }

    /// Retained as a side-effect-free settlement entry point for API compatibility.
    pub fn settle(&self) -> Result<SpotTradeSettlementAmounts, SpotTradeSettlementError> {
        self.settlement_amounts()
    }
}

impl common_entity::fsm_v3::FsmKernel for SpotTradeV3 {
    const MAX_FIELD_CHANGES: usize = Self::FIELD_COUNT as usize;
    fn write_changes(
        &self,
        after: &Self,
        event: &mut common_entity::ReplayableDomainEventV7<&common_entity::Bump>,
    ) -> Result<(), common_entity::ReplayErrorV7> {
        after.write_fields(Some(self), event)
    }

    type Command = SpotTradeV3Command;
    type Error = SpotTradeStateError;

    fn event_type(_: &Self::Command) -> u8 {
        1
    }

    /// 使用 envelope 中的权威位置与逻辑时间纯计算结算后的成交事实。
    fn derive_transition_into_unchecked(
        &self,
        metadata: &common_entity::LogEntryMetadata,
        command: Self::Command,
        after: &mut Self,
    ) -> Result<(), Self::Error> {
        let position = (metadata.lsn(), metadata.command_index());
        let logical_ts = metadata.logical_ts();
        match (self.settlement_status, command) {
            (SpotTradeSettlementStatus::Unsettled, SpotTradeV3Command::Settle) => {
                if position < (self.lsn, self.command_index) {
                    return Err(SpotTradeStateError::StaleLsn {
                        incoming_lsn: position.0,
                        current_lsn: self.lsn,
                    });
                }
                after.clone_from(self);
                after.settlement_status = SpotTradeSettlementStatus::Settled;
                after.comon_trade.version = position.0;
                after.comon_trade.updated_at = logical_ts;
                after.lsn = position.0;
                after.command_index = position.1;
                Ok(())
            }
            (SpotTradeSettlementStatus::Settled, SpotTradeV3Command::Settle) => {
                Err(SpotTradeStateError::AlreadySettled)
            }
        }
    }
}

impl From<common_entity::ReplayErrorV7> for SpotTradeStateError {
    fn from(e: common_entity::ReplayErrorV7) -> Self {
        common_entity::EntityError::from(e).into()
    }
}
