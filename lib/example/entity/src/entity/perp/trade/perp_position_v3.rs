use common_entity::{Entity, EntityError};
use rust_decimal::Decimal;
use rust_decimal::prelude::Signed;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::account::coin::Coin;
use crate::entity::common::{FundingRate, PartyId};
use crate::perp::fund::user_funding::UserFunding;
use crate::perp::trade::perp_trade_v3::PerpTradeV3;

const PERP_POSITION_V3_ENTITY_TYPE: u8 = 11;

/// 仓位使用的保证金方式。
///
/// 大白话说，核心区别就是：仓位亏损时从哪里扣钱，以及会不会影响其他仓位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MarginModeV3 {
    /// 全仓：所有全仓仓位共用账户的 Cross 保证金池。
    ///
    /// 一个全仓仓位发生亏损时，可能会动用共享资金，因此也可能影响同一账户的其他全仓仓位。
    Cross,
    /// 逐仓：这个仓位只使用单独分配给自己的保证金。
    ///
    /// 当仓位亏损到这笔保证金耗尽时，通常不会直接影响其他仓位。
    Isolated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FundingAccumulatorV3 {
    pub all_time: Decimal,
    pub since_open: Decimal,
    pub since_change: Decimal,
}
impl Default for FundingAccumulatorV3 {
    fn default() -> Self {
        Self {
            all_time: Decimal::ZERO,
            since_open: Decimal::ZERO,
            since_change: Decimal::ZERO,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PerpPositionV3Error {
    #[error("replay projection failed: {0}")]
    Replay(#[from] EntityError),
    #[error("quantity must be non-zero")]
    InvalidQuantity,
    #[error("price must be greater than zero")]
    InvalidPrice,
    #[error("leverage must be greater than zero")]
    InvalidLeverage,
    #[error("invalid margin configuration")]
    InvalidMarginConfiguration,
    #[error("position state is invalid")]
    InvalidState,
    #[error("arithmetic overflow")]
    ArithmeticOverflow,
    #[error("isolated margin is invalid")]
    InvalidIsolatedMargin,
    #[error("funding user does not match position owner")]
    FundingUserMismatch,
    #[error("funding coin does not match position market")]
    FundingCoinMismatch,
    #[error("funding settlement time precedes the position update time")]
    InvalidFundingSettlementTime,
    #[error("incoming lsn {incoming_lsn} is older than current lsn {current_lsn}")]
    StaleLsn { incoming_lsn: u64, current_lsn: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PerpPositionV3State {
    Active,
}

#[derive(Debug, Clone)]
pub enum PerpPositionV3Event {
    TradeFilled {
        trade: PerpTradeV3,
        logical_ts: u64,
        lsn: u64,
    },
    FundingSettled {
        payment: UserFunding,
        logical_ts: u64,
        lsn: u64,
    },
    FundingAmountSettled {
        party_id: PartyId,
        coin: Coin,
        signed_amount: Decimal,
        logical_ts: u64,
        lsn: u64,
    },
    LeverageUpdated {
        leverage: Decimal,
        margin_mode: MarginModeV3,
        logical_ts: u64,
        lsn: u64,
    },
    IsolatedMarginAdjusted {
        delta: Decimal,
        logical_ts: u64,
        lsn: u64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerpPositionV3Output {
    TradeApplied { closed_pnl: Decimal },
    FundingApplied { signed_amount: Decimal },
    LeverageApplied,
    IsolatedMarginApplied { margin_after: Decimal },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PerpPositionV3 {
    /// 仓位的唯一标识。
    position_id: u64,
    /// 持有该仓位的账户标识。
    party_id: PartyId,
    /// 仓位对应的币种或合约名称。
    coin: Coin,
    /// 带方向的仓位数量；正数表示多仓，负数表示空仓，零表示无仓位。
    szi: Decimal,
    /// 当前仓位的开仓均价；平仓后为空仓时为零。
    entry_px: Decimal,
    /// 仓位使用的杠杆倍数。
    leverage: Decimal,
    /// 仓位采用的保证金模式。
    margin_mode: MarginModeV3,
    /// 逐仓模式下配置的保证金金额；全仓模式下为空。
    isolated_margin: Option<Decimal>,
    /// 该仓位累计产生的已实现盈亏。
    realized_pnl: Decimal,
    /// 该仓位的累计费用记录。
    cum_fee: Decimal,
    /// 该仓位的累计资金费记录。
    cum_funding: FundingAccumulatorV3,

    /// 订单创建时间，单位为 Unix 纳秒。
    created_at: u64,
    /// 订单最后更新时间，单位为 Unix 纳秒。
    updated_at: u64,
    /// 仓位状态版本号，每次状态变更后递增。
    lsn: u64,
}

impl PerpPositionV3 {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        position_key: u64,
        party_id: PartyId,
        coin: Coin,
        signed_size: Decimal,
        entry_price: Decimal,
        leverage: Decimal,
        margin_mode: MarginModeV3,
        isolated_margin: Option<Decimal>,
        realized_pnl: Decimal,
        cum_funding: FundingAccumulatorV3,
        cum_fee: Decimal,
        version: u64,
    ) -> Result<Self, PerpPositionV3Error> {
        if signed_size.is_zero() && !entry_price.is_zero() {
            return Err(PerpPositionV3Error::InvalidState);
        }
        if !signed_size.is_zero() && entry_price <= Decimal::ZERO {
            return Err(PerpPositionV3Error::InvalidPrice);
        }
        validate_margin(leverage, margin_mode, isolated_margin)?;
        Ok(Self {
            position_id: position_key,
            party_id,
            coin,
            szi: signed_size,
            entry_px: entry_price,
            leverage,
            margin_mode,
            isolated_margin,
            realized_pnl,
            cum_fee,
            cum_funding,
            created_at: 0,
            updated_at: 0,
            lsn: version,
        })
    }
    pub fn empty(position_id: u64, party_id: PartyId, coin: Coin) -> Self {
        Self {
            position_id,
            party_id,
            coin,
            szi: Decimal::ZERO,
            entry_px: Decimal::ZERO,
            leverage: Decimal::ONE,
            margin_mode: MarginModeV3::Cross,
            isolated_margin: None,
            realized_pnl: Decimal::ZERO,
            cum_fee: Decimal::ZERO,
            cum_funding: Default::default(),
            created_at: 0,
            updated_at: 0,
            lsn: 0,
        }
    }
    pub fn position_id(&self) -> u64 {
        self.position_id
    }
    pub fn party_id(&self) -> &PartyId {
        &self.party_id
    }
    pub fn coin(&self) -> Coin {
        self.coin
    }
    pub fn signed_size(&self) -> Decimal {
        self.szi
    }
    pub fn entry_price(&self) -> Decimal {
        self.entry_px
    }
    pub fn leverage(&self) -> Decimal {
        self.leverage
    }
    pub fn margin_mode(&self) -> MarginModeV3 {
        self.margin_mode
    }
    pub fn isolated_margin(&self) -> Option<Decimal> {
        self.isolated_margin
    }
    pub fn realized_pnl(&self) -> Decimal {
        self.realized_pnl
    }
    pub fn cum_fee(&self) -> Decimal {
        self.cum_fee
    }
    pub fn cum_funding(&self) -> FundingAccumulatorV3 {
        self.cum_funding
    }
    pub fn version(&self) -> u64 {
        self.lsn
    }
    pub fn created_at(&self) -> u64 {
        self.created_at
    }
    pub fn updated_at(&self) -> u64 {
        self.updated_at
    }
    pub fn is_flat(&self) -> bool {
        self.szi.is_zero()
    }
    pub fn is_long(&self) -> bool {
        self.szi > Decimal::ZERO
    }
    pub fn is_short(&self) -> bool {
        self.szi < Decimal::ZERO
    }
    /// 计算该仓位在指定 oracle 价格和规范化资金费率下的 USDC 变动。
    pub fn funding_usdc_delta(
        &self,
        oracle_price: Decimal,
        funding_rate: FundingRate,
    ) -> Result<Option<Decimal>, PerpPositionV3Error> {
        if oracle_price <= Decimal::ZERO {
            return Err(PerpPositionV3Error::InvalidPrice);
        }
        if self.is_flat() || funding_rate.value().is_zero() {
            return Ok(None);
        }
        let amount = self
            .szi
            .checked_mul(oracle_price)
            .and_then(|value| value.checked_mul(funding_rate.value()))
            .and_then(|value| Decimal::ZERO.checked_sub(value))
            .ok_or(PerpPositionV3Error::ArithmeticOverflow)?;
        if amount.is_zero() {
            Ok(None)
        } else {
            Ok(Some(amount))
        }
    }

    /// 现值
    pub fn notional(&self, mark_price: Decimal) -> Decimal {
        self.szi.abs() * mark_price
    }
}

impl PerpPositionV3 {
    pub const FIELD_COUNT: u16 = 15;
    fn write_fields(
        &self,
        before: Option<&Self>,
        event: &mut common_entity::ReplayableDomainEventV7<&common_entity::Bump>,
    ) -> Result<(), common_entity::ReplayErrorV7> {
        if before.is_none_or(|old| old.position_id != self.position_id) {
            event.add_u64(1, before.map(|old| old.position_id), Some(self.position_id))?;
        }
        if before.is_none_or(|old| old.party_id != self.party_id) {
            event.add_str(
                2,
                before.map(|old| old.party_id.as_str()),
                Some(self.party_id.as_str()),
            )?;
        }
        if before.is_none_or(|old| old.coin != self.coin) {
            event.add_u32(
                3,
                before.map(|old| old.coin.index()),
                Some(self.coin.index()),
            )?;
        }
        if before.is_none_or(|old| old.szi != self.szi) {
            event.add_u128(
                4,
                before.map(|old| u128::from_le_bytes(old.szi.serialize())),
                Some(u128::from_le_bytes(self.szi.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.entry_px != self.entry_px) {
            event.add_u128(
                5,
                before.map(|old| u128::from_le_bytes(old.entry_px.serialize())),
                Some(u128::from_le_bytes(self.entry_px.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.leverage != self.leverage) {
            event.add_u128(
                6,
                before.map(|old| u128::from_le_bytes(old.leverage.serialize())),
                Some(u128::from_le_bytes(self.leverage.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.margin_mode != self.margin_mode) {
            event.add_u32(
                7,
                before.map(|old| old.margin_mode as u32),
                Some(self.margin_mode as u32),
            )?;
        }
        if before.is_none_or(|old| old.isolated_margin != self.isolated_margin) {
            event.add_u128(
                8,
                before.and_then(|old| {
                    old.isolated_margin
                        .map(|value| u128::from_le_bytes(value.serialize()))
                }),
                self.isolated_margin
                    .map(|value| u128::from_le_bytes(value.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.realized_pnl != self.realized_pnl) {
            event.add_u128(
                9,
                before.map(|old| u128::from_le_bytes(old.realized_pnl.serialize())),
                Some(u128::from_le_bytes(self.realized_pnl.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.cum_fee != self.cum_fee) {
            event.add_u128(
                10,
                before.map(|old| u128::from_le_bytes(old.cum_fee.serialize())),
                Some(u128::from_le_bytes(self.cum_fee.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.cum_funding.all_time != self.cum_funding.all_time) {
            event.add_u128(
                11,
                before.map(|old| u128::from_le_bytes(old.cum_funding.all_time.serialize())),
                Some(u128::from_le_bytes(self.cum_funding.all_time.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.cum_funding.since_open != self.cum_funding.since_open) {
            event.add_u128(
                12,
                before.map(|old| u128::from_le_bytes(old.cum_funding.since_open.serialize())),
                Some(u128::from_le_bytes(self.cum_funding.since_open.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.cum_funding.since_change != self.cum_funding.since_change) {
            event.add_u128(
                13,
                before.map(|old| u128::from_le_bytes(old.cum_funding.since_change.serialize())),
                Some(u128::from_le_bytes(
                    self.cum_funding.since_change.serialize(),
                )),
            )?;
        }
        if before.is_none_or(|old| old.created_at != self.created_at) {
            event.add_u64(14, before.map(|old| old.created_at), Some(self.created_at))?;
        }
        if before.is_none_or(|old| old.updated_at != self.updated_at) {
            event.add_u64(15, before.map(|old| old.updated_at), Some(self.updated_at))?;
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

impl PerpPositionV3 {
    pub fn partition(&self) -> u8 {
        (common_entity::stable_string_entity_id(self.party_id.as_ref()) % 256) as u8
    }
}

impl Entity for PerpPositionV3 {
    fn entity_id(&self) -> u64 {
        self.position_id
    }

    fn is_derived() -> bool {
        false
    }

    fn entity_type() -> u8 {
        PERP_POSITION_V3_ENTITY_TYPE
    }

    fn lsn(&self) -> u64 {
        self.lsn
    }

    fn owner_id(&self) -> common_entity::PartyId {
        self.party_id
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
fn validate_margin(
    leverage: Decimal,
    mode: MarginModeV3,
    isolated: Option<Decimal>,
) -> Result<(), PerpPositionV3Error> {
    if leverage <= Decimal::ZERO {
        return Err(PerpPositionV3Error::InvalidLeverage);
    }
    match mode {
        MarginModeV3::Cross if isolated.is_some() => {
            Err(PerpPositionV3Error::InvalidMarginConfiguration)
        }
        MarginModeV3::Isolated if isolated.is_none_or(|v| v < Decimal::ZERO) => {
            Err(PerpPositionV3Error::InvalidMarginConfiguration)
        }
        _ => Ok(()),
    }
}

impl PerpPositionV3 {
    fn apply_trade(
        &mut self,
        signed_quantity: Decimal,
        trade_price: Decimal,
    ) -> Result<Decimal, PerpPositionV3Error> {
        if signed_quantity.is_zero() {
            return Err(PerpPositionV3Error::InvalidQuantity);
        }
        if trade_price <= Decimal::ZERO {
            return Err(PerpPositionV3Error::InvalidPrice);
        }
        let old = self.szi;
        let (new_size, realized, new_entry) = if old.is_zero() {
            (signed_quantity, Decimal::ZERO, trade_price)
        } else if old.signum() == signed_quantity.signum() {
            let total = old
                .checked_add(signed_quantity)
                .ok_or(PerpPositionV3Error::ArithmeticOverflow)?;
            let weighted = old
                .abs()
                .checked_mul(self.entry_px)
                .and_then(|v| {
                    signed_quantity
                        .abs()
                        .checked_mul(trade_price)
                        .and_then(|w| v.checked_add(w))
                })
                .and_then(|v| v.checked_div(total.abs()))
                .ok_or(PerpPositionV3Error::ArithmeticOverflow)?;
            (total, Decimal::ZERO, weighted)
        } else {
            let closing = old.abs().min(signed_quantity.abs());
            let delta = trade_price
                .checked_sub(self.entry_px)
                .ok_or(PerpPositionV3Error::ArithmeticOverflow)?;
            let pnl = closing
                .checked_mul(delta)
                .and_then(|v| {
                    if old.is_sign_negative() {
                        Decimal::ZERO.checked_sub(v)
                    } else {
                        Some(v)
                    }
                })
                .ok_or(PerpPositionV3Error::ArithmeticOverflow)?;
            let total = old
                .checked_add(signed_quantity)
                .ok_or(PerpPositionV3Error::ArithmeticOverflow)?;
            (
                total,
                pnl,
                if total.is_zero() {
                    Decimal::ZERO
                } else if total.signum() == old.signum() {
                    self.entry_px
                } else {
                    trade_price
                },
            )
        };
        let cumulative = self
            .realized_pnl
            .checked_add(realized)
            .ok_or(PerpPositionV3Error::ArithmeticOverflow)?;
        self.szi = new_size;
        self.entry_px = new_entry;
        self.realized_pnl = cumulative;
        if old.is_zero() || old.signum() != new_size.signum() || new_size.is_zero() {
            self.cum_funding.since_open = Decimal::ZERO;
            self.cum_funding.since_change = Decimal::ZERO;
        }
        Ok(realized)
    }

    fn apply_fill(&mut self, trade: &PerpTradeV3) -> Result<(), PerpPositionV3Error> {
        use PerpPositionV3Error::*;
        let base = &trade.trade_base;
        if trade.kind == crate::PerpTradeKind::InsuranceFundTransfer
            || self.coin != base.symbol.base
        {
            return Err(InvalidState);
        }
        if base.size <= Decimal::ZERO {
            return Err(InvalidQuantity);
        }
        let taker_buys = base.taker_side == crate::OrderSide::Buy;
        let (buy, fee) = if self.party_id == base.taker_party {
            (taker_buys, base.taker_fee)
        } else if self.party_id == base.maker_party {
            (!taker_buys, base.maker_fee)
        } else {
            return Err(InvalidState);
        };
        let cum_fee = self.cum_fee.checked_add(fee).ok_or(ArithmeticOverflow)?;
        self.apply_trade(if buy { base.size } else { -base.size }, base.price)?;
        self.cum_fee = cum_fee;
        Ok(())
    }

    fn apply_funding(
        &mut self,
        party_id: PartyId,
        coin: Coin,
        signed_amount: Decimal,
        logical_ts: u64,
    ) -> Result<(), PerpPositionV3Error> {
        if party_id != self.party_id {
            return Err(PerpPositionV3Error::FundingUserMismatch);
        }
        if coin != self.coin {
            return Err(PerpPositionV3Error::FundingCoinMismatch);
        }
        if logical_ts < self.updated_at {
            return Err(PerpPositionV3Error::InvalidFundingSettlementTime);
        }

        let cum_funding = FundingAccumulatorV3 {
            all_time: self
                .cum_funding
                .all_time
                .checked_add(signed_amount)
                .ok_or(PerpPositionV3Error::ArithmeticOverflow)?,
            since_open: self
                .cum_funding
                .since_open
                .checked_add(signed_amount)
                .ok_or(PerpPositionV3Error::ArithmeticOverflow)?,
            since_change: self
                .cum_funding
                .since_change
                .checked_add(signed_amount)
                .ok_or(PerpPositionV3Error::ArithmeticOverflow)?,
        };
        self.cum_funding = cum_funding;

        Ok(())
    }
}

impl common_entity::fsm_v3::FsmKernel for PerpPositionV3 {
    const MAX_FIELD_CHANGES: usize = Self::FIELD_COUNT as usize;
    fn write_changes(
        &self,
        after: &Self,
        event: &mut common_entity::ReplayableDomainEventV7<&common_entity::Bump>,
    ) -> Result<(), common_entity::ReplayErrorV7> {
        after.write_fields(Some(self), event)
    }

    type Command = PerpPositionV3Event;
    type Error = PerpPositionV3Error;

    fn derive_transition_into_unchecked(
        &self,
        metadata: &common_entity::LogEntryMetadata,
        event: Self::Command,
        after: &mut Self,
    ) -> Result<(), Self::Error> {
        let lsn = metadata.lsn();
        let logical_ts = metadata.logical_ts();
        use PerpPositionV3Error::*;
        if lsn < self.lsn {
            return Err(StaleLsn {
                incoming_lsn: lsn,
                current_lsn: self.lsn,
            });
        }
        let mut next = *self;
        match event {
            PerpPositionV3Event::TradeFilled { trade, .. } => next.apply_fill(&trade)?,
            PerpPositionV3Event::FundingSettled { payment, .. } => next.apply_funding(
                *payment.party_id(),
                payment.coin().base,
                payment.usdc(),
                logical_ts,
            )?,
            PerpPositionV3Event::FundingAmountSettled {
                party_id,
                coin,
                signed_amount,
                ..
            } => next.apply_funding(party_id, coin, signed_amount, logical_ts)?,
            PerpPositionV3Event::LeverageUpdated {
                leverage,
                margin_mode,
                ..
            } => {
                validate_margin(leverage, margin_mode, self.isolated_margin)?;
                next.leverage = leverage;
                next.margin_mode = margin_mode;
            }
            PerpPositionV3Event::IsolatedMarginAdjusted { delta, .. } => {
                let current = self.isolated_margin.ok_or(InvalidMarginConfiguration)?;
                let margin = current.checked_add(delta).ok_or(ArithmeticOverflow)?;
                if margin < Decimal::ZERO {
                    return Err(InvalidIsolatedMargin);
                }
                next.isolated_margin = Some(margin);
            }
        }
        next.updated_at = logical_ts;
        next.lsn = lsn;
        *after = next;
        Ok(())
    }

    fn event_type(command: &Self::Command) -> u8 {
        match command {
            PerpPositionV3Event::TradeFilled { .. } => 1,
            PerpPositionV3Event::FundingSettled { .. } => 2,
            PerpPositionV3Event::FundingAmountSettled { .. } => 3,
            PerpPositionV3Event::LeverageUpdated { .. } => 4,
            PerpPositionV3Event::IsolatedMarginAdjusted { .. } => 5,
        }
    }
}

impl From<common_entity::ReplayErrorV7> for PerpPositionV3Error {
    fn from(e: common_entity::ReplayErrorV7) -> Self {
        common_entity::EntityError::from(e).into()
    }
}
