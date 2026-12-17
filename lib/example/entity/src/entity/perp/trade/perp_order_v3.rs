use common_entity::{AggregateRole, Entity, EntityError, EntityMutationModel, FourColorArchetype};
use rust_decimal::Decimal;
use thiserror::Error;

use crate::entity::common::common_order::OrderBase;
use crate::entity::common::common_trade::TradeBase;
use crate::entity::{OrderSide, OrderTif, PerpTradeKind, PerpTradeV3, SpotOrderStatus};

const PERP_ORDER_V3_ENTITY_TYPE: u8 = 9;

/// 永续订单生命周期事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PerpOrderV3Event {
    Match {
        makers: Vec<PerpOrderV3>,
        input: MatchPerpOrderV3Input,
        timestamp: u64,
        lsn: u64,
    },
    ReplaceOrFill {
        price: Decimal,
        size: Decimal,
        makers: Vec<PerpOrderV3>,
        input: MatchPerpOrderV3Input,
        timestamp: u64,
        lsn: u64,
    },
    Modify {
        price: Decimal,
        size: Decimal,
        timestamp: u64,
        lsn: u64,
    },
    Cancel {
        timestamp: u64,
        lsn: u64,
    },
}

impl PerpOrderV3Event {
    pub const fn lsn(&self) -> u64 {
        match self {
            Self::Match { lsn, .. }
            | Self::ReplaceOrFill { lsn, .. }
            | Self::Modify { lsn, .. }
            | Self::Cancel { lsn, .. } => *lsn,
        }
    }
}

/// 永续订单撮合所需的稳定业务输入。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatchPerpOrderV3Input {
    pub match_id: u64,
    pub maker_fee_rate: Decimal,
    pub taker_fee_rate: Decimal,
    pub timestamp: u64,
}

/// 永续订单撮合后的订单与成交事实。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchPerpOrderV3Output {
    Resting {
        taker_order_after: PerpOrderV3,
    },
    PartiallyFilled {
        taker_order_after: PerpOrderV3,
        maker_orders_after: Vec<PerpOrderV3>,
        created_trades: Vec<PerpTradeV3>,
    },
    Filled {
        filled_taker_order_after: PerpOrderV3,
        maker_orders_after: Vec<PerpOrderV3>,
        created_trades: Vec<PerpTradeV3>,
    },
    CanceledAfterPartialFill {
        canceled_taker_order_after: PerpOrderV3,
        maker_orders_after: Vec<PerpOrderV3>,
        created_trades: Vec<PerpTradeV3>,
    },
    Rejected {
        rejected_taker_order_after: PerpOrderV3,
    },
}

impl MatchPerpOrderV3Output {
    pub fn into_parts(self) -> (PerpOrderV3, Vec<PerpOrderV3>, Vec<PerpTradeV3>) {
        match self {
            Self::Resting { taker_order_after } => (taker_order_after, Vec::new(), Vec::new()),
            Self::Rejected {
                rejected_taker_order_after,
            } => (rejected_taker_order_after, Vec::new(), Vec::new()),
            Self::PartiallyFilled {
                taker_order_after,
                maker_orders_after,
                created_trades,
            } => (taker_order_after, maker_orders_after, created_trades),
            Self::Filled {
                filled_taker_order_after,
                maker_orders_after,
                created_trades,
            } => (filled_taker_order_after, maker_orders_after, created_trades),
            Self::CanceledAfterPartialFill {
                canceled_taker_order_after,
                maker_orders_after,
                created_trades,
            } => (
                canceled_taker_order_after,
                maker_orders_after,
                created_trades,
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PerpOrderV3Error {
    #[error("replay projection failed: {0}")]
    Replay(#[from] EntityError),
    #[error("order is terminal")]
    Terminal,
    #[error("order facts are invalid")]
    InvalidOrder,
    #[error("modified order is invalid")]
    InvalidModification,
    #[error("fee rate or match id is invalid")]
    InvalidFeeRate,
    #[error("event timestamp precedes an order timestamp")]
    TimestampRegression,
    #[error("arithmetic overflow while changing order")]
    ArithmeticOverflow,
    #[error("stale lsn {incoming_lsn}; current lsn is {current_lsn}")]
    StaleLsn { incoming_lsn: u64, current_lsn: u64 },
}

/// 永续订单实体，共享订单价格、数量与触发价的语义单位。
///
/// 订单 LSN 来自全局 command；一次撮合中的 taker、maker 与多次内部推进共享事件 LSN。
#[derive(Debug, Clone, Copy, PartialEq, Eq, common_entity::Entity)]
#[v7(crate_path = common_entity)]
pub struct PerpOrderV3 {
    #[v7(id = 1, codec = "str", path = "owner")]
    #[v7(id = 2, codec = "u64", path = "order_id")]
    #[v7(id = 3, codec = "u32", path = "symbol", encode = crate::v7::symbol)]
    #[v7(id = 4, codec = "enum_u32", path = "side")]
    #[v7(id = 5, codec = "u128", path = "limit_px", encode = crate::v7::decimal)]
    #[v7(id = 6, codec = "u128", path = "size", encode = crate::v7::decimal)]
    #[v7(id = 7, codec = "u128", path = "orig_size", encode = crate::v7::decimal)]
    #[v7(id = 8, codec = "enum_u32", path = "execution")]
    #[v7(id = 9, codec = "enum_u32", path = "tif")]
    #[v7(id = 10, codec = "enum_u32", path = "trigger")]
    #[v7(id = 11, codec = "u128", path = "trigger_px", optional, encode = crate::v7::decimal)]
    #[v7(id = 12, codec = "u128", path = "group_relation", encode = crate::v7::relation)]
    #[v7(id = 13, codec = "bool", path = "is_position_tpsl")]
    #[v7(id = 14, codec = "bool", path = "reduce_only")]
    #[v7(id = 15, codec = "enum_u32", path = "status")]
    #[v7(id = 16, codec = "u128", path = "buy_quote_principal_frozen", encode = crate::v7::decimal)]
    #[v7(id = 17, codec = "u64", path = "buy_quote_fee_reserve_bps")]
    #[v7(id = 18, codec = "u128", path = "buy_quote_fee_reserve_frozen", encode = crate::v7::decimal)]
    #[v7(id = 19, codec = "u128", path = "buy_quote_principal_paid", encode = crate::v7::decimal)]
    #[v7(id = 20, codec = "u128", path = "buy_quote_fee_reserve_paid", encode = crate::v7::decimal)]
    #[v7(id = 21, codec = "u128", path = "buy_quote_principal_unfrozen", encode = crate::v7::decimal)]
    #[v7(id = 22, codec = "u128", path = "buy_quote_fee_reserve_unfrozen", encode = crate::v7::decimal)]
    #[v7(id = 23, codec = "u128", path = "sell_quote_fee_paid", encode = crate::v7::decimal)]
    #[v7(id = 24, codec = "u128", path = "sell_base_principal_frozen", encode = crate::v7::decimal)]
    #[v7(id = 25, codec = "u128", path = "sell_base_principal_unfrozen", encode = crate::v7::decimal)]
    #[v7(id = 26, codec = "bytes", path = "cloid", optional, encode = crate::v7::cloid)]
    #[v7(id = 27, codec = "u64", path = "created_at")]
    #[v7(id = 28, codec = "u64", path = "updated_at")]
    pub comon_order: OrderBase,
    /// 是否仅允许减少既有敞口。实体保存意图，不在订单内模拟仓位。
    #[v7(id = 29, codec = "bool")]
    pub reduce_only: bool,
    /// 是否是强平流程发出的风险订单。
    #[v7(id = 30, codec = "bool")]
    pub is_liquidation: bool,
}

impl PerpOrderV3 {
    /// 使用事件提供的权威 LSN 原子推进订单；允许跳号和相等 LSN，拒绝 stale LSN。
    fn transition_working(
        &mut self,
        envelope_lsn: u64,
        envelope_logical_ts: u64,
        mut event: PerpOrderV3Event,
    ) -> Result<(), PerpOrderV3Error> {
        match &mut event {
            PerpOrderV3Event::Match { timestamp, lsn, .. }
            | PerpOrderV3Event::ReplaceOrFill { timestamp, lsn, .. }
            | PerpOrderV3Event::Modify { timestamp, lsn, .. }
            | PerpOrderV3Event::Cancel { timestamp, lsn } => {
                *timestamp = envelope_logical_ts;
                *lsn = envelope_lsn;
            }
        }
        if is_terminal(self.comon_order.status) {
            return Err(PerpOrderV3Error::Terminal);
        }
        let lsn = event.lsn();
        validate_lsn(&self.comon_order, lsn)?;
        let next = match event {
            PerpOrderV3Event::Match {
                mut makers,
                mut input,
                timestamp,
                ..
            } => {
                input.timestamp = timestamp;
                match_into(self, &mut makers, input, lsn, |_| {})?
            }
            PerpOrderV3Event::ReplaceOrFill {
                price,
                size,
                mut makers,
                mut input,
                timestamp,
                ..
            } => {
                let replaced = modified(self, price, size, timestamp, lsn, true)?;
                input.timestamp = timestamp;
                match_into(&replaced, &mut makers, input, lsn, |_| {})?
            }
            PerpOrderV3Event::Modify {
                price,
                size,
                timestamp,
                ..
            } => modified(self, price, size, timestamp, lsn, true)?,
            PerpOrderV3Event::Cancel { timestamp, .. } => {
                validate_timestamp(&self.comon_order, timestamp)?;
                let mut next = *self;
                next.comon_order.status = SpotOrderStatus::Canceled;
                advance(&mut next.comon_order, timestamp, lsn);
                next
            }
        };
        *self = next;
        Ok(())
    }
}

impl common_entity::fsm_v3::FsmKernel for PerpOrderV3 {
    const MAX_FIELD_CHANGES: usize = Self::FIELD_COUNT as usize;
    fn write_changes(
        &self,
        after: &Self,
        event: &mut common_entity::ReplayableDomainEventV7<&common_entity::Bump>,
    ) -> Result<(), common_entity::ReplayErrorV7> {
        after.write_fields(Some(self), event)
    }

    type Command = PerpOrderV3Event;
    type Error = PerpOrderV3Error;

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
        match command {
            PerpOrderV3Event::Match { .. } => 1,
            PerpOrderV3Event::ReplaceOrFill { .. } => 2,
            PerpOrderV3Event::Modify { .. } => 3,
            PerpOrderV3Event::Cancel { .. } => 4,
        }
    }
}

pub fn compute_match(
    current: &PerpOrderV3,
    mut makers: Vec<PerpOrderV3>,
    input: MatchPerpOrderV3Input,
    lsn: u64,
) -> Result<(PerpOrderV3, MatchPerpOrderV3Output), PerpOrderV3Error> {
    let mut trades = Vec::new();
    let taker = match_into(current, &mut makers, input, lsn, |trade| trades.push(trade))?;
    let outcome = match taker.comon_order.status {
        SpotOrderStatus::Filled => MatchPerpOrderV3Output::Filled {
            filled_taker_order_after: taker,
            maker_orders_after: makers,
            created_trades: trades,
        },
        SpotOrderStatus::Rejected => MatchPerpOrderV3Output::Rejected {
            rejected_taker_order_after: taker,
        },
        SpotOrderStatus::Canceled => MatchPerpOrderV3Output::CanceledAfterPartialFill {
            canceled_taker_order_after: taker,
            maker_orders_after: makers,
            created_trades: trades,
        },
        SpotOrderStatus::PartiallyFilled => MatchPerpOrderV3Output::PartiallyFilled {
            taker_order_after: taker,
            maker_orders_after: makers,
            created_trades: trades,
        },
        SpotOrderStatus::Pending | SpotOrderStatus::Open => MatchPerpOrderV3Output::Resting {
            taker_order_after: taker,
        },
    };
    Ok((taker, outcome))
}

#[cfg(feature = "work-contract")]
#[inline]
fn record_maker_visit() {
    use common_entity::harness::work_guard::WorkProbe;
    WorkProbe::record_iteration();
    WorkProbe::record_record_scan();
}

// FSM 只需要 taker 终态。复用命令的 maker 存储，逐笔校验并交给调用方处理成交。
fn match_into(
    current: &PerpOrderV3,
    makers: &mut [PerpOrderV3],
    input: MatchPerpOrderV3Input,
    lsn: u64,
    mut emit: impl FnMut(PerpTradeV3),
) -> Result<PerpOrderV3, PerpOrderV3Error> {
    validate_order(current)?;
    validate_timestamp(&current.comon_order, input.timestamp)?;
    if input.match_id == 0
        || input.maker_fee_rate < Decimal::ZERO
        || input.taker_fee_rate < Decimal::ZERO
    {
        return Err(PerpOrderV3Error::InvalidFeeRate);
    }
    for maker in makers.iter() {
        #[cfg(feature = "work-contract")]
        record_maker_visit();
        validate_maker(maker)?;
        validate_timestamp(&maker.comon_order, input.timestamp)?;
        validate_lsn(&maker.comon_order, lsn)?;
    }

    let mut taker = *current;
    if taker.comon_order.effective_tif() == OrderTif::Alo
        && makers.iter().any(|maker| {
            #[cfg(feature = "work-contract")]
            record_maker_visit();
            compatible(&taker, maker) && crosses(&taker, maker)
        })
    {
        taker.comon_order.status = SpotOrderStatus::Rejected;
        advance(&mut taker.comon_order, input.timestamp, lsn);
        return Ok(taker);
    }

    let mut ordinal = 0_u64;
    use std::fmt::Write;
    let mut reference_id = crate::entity::common::InlineId::new();
    write!(&mut reference_id, "{}", input.match_id)
        .map_err(|_| PerpOrderV3Error::ArithmeticOverflow)?;
    for maker in makers.iter_mut() {
        if taker.comon_order.size == Decimal::ZERO {
            break;
        }
        #[cfg(feature = "work-contract")]
        record_maker_visit();
        if !compatible(&taker, maker) || !crosses(&taker, maker) {
            continue;
        }
        let fill = taker.comon_order.size.min(maker.comon_order.size);
        let notional = maker
            .comon_order
            .limit_px
            .checked_mul(fill)
            .ok_or(PerpOrderV3Error::ArithmeticOverflow)?;
        let taker_fee = notional
            .checked_mul(input.taker_fee_rate)
            .ok_or(PerpOrderV3Error::ArithmeticOverflow)?;
        let maker_fee = notional
            .checked_mul(input.maker_fee_rate)
            .ok_or(PerpOrderV3Error::ArithmeticOverflow)?;
        taker.comon_order.size = taker
            .comon_order
            .size
            .checked_sub(fill)
            .ok_or(PerpOrderV3Error::ArithmeticOverflow)?;
        maker.comon_order.size = maker
            .comon_order
            .size
            .checked_sub(fill)
            .ok_or(PerpOrderV3Error::ArithmeticOverflow)?;
        maker.comon_order.status = if maker.comon_order.size == Decimal::ZERO {
            SpotOrderStatus::Filled
        } else {
            SpotOrderStatus::PartiallyFilled
        };
        advance(&mut maker.comon_order, input.timestamp, lsn);
        ordinal = ordinal
            .checked_add(1)
            .ok_or(PerpOrderV3Error::ArithmeticOverflow)?;
        let trade_id = input
            .match_id
            .checked_mul(1_000_000)
            .and_then(|base| base.checked_add(ordinal))
            .ok_or(PerpOrderV3Error::ArithmeticOverflow)?;
        emit(PerpTradeV3 {
            trade_base: TradeBase {
                trade_id,
                symbol: taker.comon_order.symbol,
                taker_party: taker.comon_order.owner,
                maker_party: maker.comon_order.owner,
                taker_order_id: taker.comon_order.order_id,
                maker_order_id: maker.comon_order.order_id,
                taker_side: taker.comon_order.side,
                price: maker.comon_order.limit_px,
                size: fill,
                taker_fee,
                maker_fee,
                created_at: input.timestamp,
                updated_at: input.timestamp,
                version: lsn,
            },
            state: crate::entity::PerpTradeV3State::Unsettled,
            kind: if taker.is_liquidation {
                PerpTradeKind::Liquidation
            } else {
                PerpTradeKind::Normal
            },
            reference_id: Some(reference_id),
            taker_start_position: Decimal::ZERO,
            maker_start_position: Decimal::ZERO,
            taker_closed_pnl: Decimal::ZERO,
            maker_closed_pnl: Decimal::ZERO,
            liquidation: None,
        });
    }

    taker.comon_order.status = if taker.comon_order.size == Decimal::ZERO {
        SpotOrderStatus::Filled
    } else if ordinal == 0 {
        if taker.comon_order.effective_tif() == OrderTif::Ioc {
            SpotOrderStatus::Rejected
        } else if taker.comon_order.status == SpotOrderStatus::Pending {
            SpotOrderStatus::Open
        } else {
            taker.comon_order.status
        }
    } else if taker.comon_order.effective_tif() == OrderTif::Ioc {
        SpotOrderStatus::Canceled
    } else {
        SpotOrderStatus::PartiallyFilled
    };
    advance(&mut taker.comon_order, input.timestamp, lsn);

    Ok(taker)
}

fn modified(
    current: &PerpOrderV3,
    price: Decimal,
    total_size: Decimal,
    timestamp: u64,
    lsn: u64,
    apply_metadata: bool,
) -> Result<PerpOrderV3, PerpOrderV3Error> {
    validate_order(current)?;
    validate_timestamp(&current.comon_order, timestamp)?;
    let filled = current
        .comon_order
        .orig_size
        .checked_sub(current.comon_order.size)
        .ok_or(PerpOrderV3Error::ArithmeticOverflow)?;
    if price <= Decimal::ZERO || total_size <= filled {
        return Err(PerpOrderV3Error::InvalidModification);
    }
    let mut next = current.clone();
    next.comon_order.limit_px = price;
    next.comon_order.orig_size = total_size;
    next.comon_order.size = total_size
        .checked_sub(filled)
        .ok_or(PerpOrderV3Error::ArithmeticOverflow)?;
    next.comon_order.updated_at = timestamp;
    if apply_metadata {
        next.comon_order.lsn = lsn;
    }
    Ok(next)
}

fn validate_order(order: &PerpOrderV3) -> Result<(), PerpOrderV3Error> {
    let base = &order.comon_order;
    if !base.has_consistent_execution_facts()
        || base.orig_size <= Decimal::ZERO
        || base.size < Decimal::ZERO
        || base.size > base.orig_size
        || base.limit_px <= Decimal::ZERO
        || is_terminal(base.status)
    {
        return Err(PerpOrderV3Error::InvalidOrder);
    }
    Ok(())
}

fn validate_maker(order: &PerpOrderV3) -> Result<(), PerpOrderV3Error> {
    let base = &order.comon_order;
    if !base.has_consistent_execution_facts()
        || base.orig_size <= Decimal::ZERO
        || base.size <= Decimal::ZERO
        || base.size > base.orig_size
        || base.limit_px <= Decimal::ZERO
    {
        return Err(PerpOrderV3Error::InvalidOrder);
    }
    Ok(())
}

fn validate_timestamp(order: &OrderBase, timestamp: u64) -> Result<(), PerpOrderV3Error> {
    if timestamp < order.created_at || timestamp < order.updated_at {
        Err(PerpOrderV3Error::TimestampRegression)
    } else {
        Ok(())
    }
}

fn validate_lsn(order: &OrderBase, lsn: u64) -> Result<(), PerpOrderV3Error> {
    if lsn < order.lsn {
        Err(PerpOrderV3Error::StaleLsn {
            incoming_lsn: lsn,
            current_lsn: order.lsn,
        })
    } else {
        Ok(())
    }
}

fn compatible(taker: &PerpOrderV3, maker: &PerpOrderV3) -> bool {
    maker.comon_order.order_id != taker.comon_order.order_id
        && maker.comon_order.side != taker.comon_order.side
        && maker.comon_order.symbol == taker.comon_order.symbol
        && matches!(
            maker.comon_order.status,
            SpotOrderStatus::Open | SpotOrderStatus::PartiallyFilled
        )
}

fn crosses(taker: &PerpOrderV3, maker: &PerpOrderV3) -> bool {
    match taker.comon_order.side {
        OrderSide::Buy => taker.comon_order.limit_px >= maker.comon_order.limit_px,
        OrderSide::Sell => taker.comon_order.limit_px <= maker.comon_order.limit_px,
    }
}

fn advance(order: &mut OrderBase, timestamp: u64, lsn: u64) {
    order.lsn = lsn;
    order.updated_at = timestamp;
}

fn is_terminal(status: SpotOrderStatus) -> bool {
    matches!(
        status,
        SpotOrderStatus::Filled | SpotOrderStatus::Canceled | SpotOrderStatus::Rejected
    )
}

impl PerpOrderV3 {
    pub const FIELD_COUNT: u16 = 30;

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

impl PerpOrderV3 {
    pub fn partition(&self) -> u8 {
        (common_entity::stable_string_entity_id(self.comon_order.owner.as_ref()) % 256) as u8
    }
}

impl Entity for PerpOrderV3 {
    fn entity_id(&self) -> u64 {
        self.comon_order.order_id
    }

    fn is_derived() -> bool {
        false
    }

    fn entity_type() -> u8 {
        PERP_ORDER_V3_ENTITY_TYPE
    }

    fn lsn(&self) -> u64 {
        self.comon_order.lsn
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
        self.comon_order.owner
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

impl From<common_entity::ReplayErrorV7> for PerpOrderV3Error {
    fn from(e: common_entity::ReplayErrorV7) -> Self {
        common_entity::EntityError::from(e).into()
    }
}
