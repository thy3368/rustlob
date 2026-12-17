use common_entity::{Entity, EntityError, LogEntry, LogEntryMetadata};
use lob_repo_v2::lob::LobOrder;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::account::coin::{CoinAmount, CoinAmountError};
use crate::common::PriceType;
use crate::entity::common::common_order::{
    Cloid, OrderBase, OrderTrigger, SpotAmountConversionError,
};
use crate::entity::common::order_primitives::{
    OrderGroupRelation, OrderSide, OrderTif, OrderTriggerRole, OrderType, SpotOrderStatus,
};

/// 创建现货订单所需的业务事实。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaceSpotOrderPipelineV2Cmd {
    pub party_id: crate::entity::common::PartyId,
    pub order_id: u64,
    pub symbol: crate::account::symbol::Symbol,
    pub side: OrderSide,
    pub price: Decimal,
    pub size: Decimal,
    pub order_type: OrderType,
    pub relation: OrderGroupRelation,
    pub cloid: Option<Cloid>,
    pub fee_bps: u64,
}

/// 现货订单业务命令；创建分支直接携带入口日志。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpotOrderV7Command {
    Create(LogEntry<PlaceSpotOrderPipelineV2Cmd>),
    Freeze,
    MatchedAsTaker {
        filled_size: Decimal,
        quote_notional: Decimal,
        quote_fee: Decimal,
    },
    MatchedAsMaker {
        filled_size: Decimal,
        quote_notional: Decimal,
        quote_fee: Decimal,
    },
    RejectedAsTaker,
    Modify {
        price: Decimal,
        size: Decimal,
        tif: Option<OrderTif>,
        cloid: Option<Cloid>,
    },
    Cancel,
}

impl SpotOrderV7Command {
    const fn event_type(&self) -> u8 {
        match self {
            SpotOrderV7Command::Create(_) => 1,
            SpotOrderV7Command::Freeze => 2,
            SpotOrderV7Command::MatchedAsTaker { .. } => 3,
            SpotOrderV7Command::MatchedAsMaker { .. } => 4,
            SpotOrderV7Command::RejectedAsTaker => 5,
            SpotOrderV7Command::Modify { .. } => 6,
            SpotOrderV7Command::Cancel => 7,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]

///todo 增加累计 冻结金额，解冻金额，支付金额（fill,fee);增加增量资金变化 1，创建冻结，2，fill,
/// 3,cancel, 4.modify 用以创建balance的event
pub struct SpotOrderV7 {
    order_base: OrderBase,
    command_index: u32,
}

impl SpotOrderV7 {
    /// 由创建命令建立一个 `Pending` 订单。
    pub fn create(command: SpotOrderV7Command) -> Result<Self, EntityError> {
        let SpotOrderV7Command::Create(command) = command else {
            return Err(err("spot order creation requires a create command"));
        };
        let lsn = command.lsn();
        let command_index = command.command_index();
        let logical_ts = command.logical_ts();
        let command = command.into_payload();
        let (execution, tif, trigger, trigger_px) = match command.order_type {
            OrderType::Limit { tif } => (PriceType::Limit, tif, OrderTrigger::None, None),
            OrderType::Trigger {
                is_market,
                trigger_price,
                tpsl,
            } => (
                if is_market {
                    PriceType::Market
                } else {
                    PriceType::Limit
                },
                if is_market {
                    OrderTif::Ioc
                } else {
                    OrderTif::Gtc
                },
                match tpsl {
                    OrderTriggerRole::TakeProfit => OrderTrigger::TakeProfit,
                    OrderTriggerRole::StopLoss => OrderTrigger::StopLoss,
                },
                Some(Decimal::from(trigger_price)),
            ),
        };
        let mut order = OrderBase {
            owner: command.party_id,
            order_id: command.order_id,
            symbol: command.symbol,
            side: command.side,
            limit_px: command.price,
            size: command.size,
            orig_size: command.size,
            execution,
            tif,
            trigger,
            trigger_px,
            group_relation: command.relation,
            status: SpotOrderStatus::Pending,
            cloid: command.cloid,
            created_at: logical_ts,
            updated_at: logical_ts,
            lsn,
            ..OrderBase::default()
        };
        order.buy_quote_fee_reserve_bps = if order.side == OrderSide::Buy {
            command.fee_bps
        } else {
            0
        };
        order.buy_quote_fee_reserve_frozen = Decimal::ZERO;
        order.buy_quote_fee_reserve_paid = Decimal::ZERO;
        order.buy_quote_principal_frozen = Decimal::ZERO;
        order.buy_quote_principal_paid = Decimal::ZERO;
        order.buy_quote_principal_unfrozen = Decimal::ZERO;
        order.buy_quote_fee_reserve_unfrozen = Decimal::ZERO;
        order.sell_quote_fee_paid = Decimal::ZERO;
        order.sell_base_principal_frozen = Decimal::ZERO;
        order.sell_base_principal_unfrozen = Decimal::ZERO;
        Self::from_record_at(order, command_index)
    }

    pub fn single(mut order: OrderBase) -> Self {
        order.status = SpotOrderStatus::Pending;
        order.group_relation = OrderGroupRelation::Standalone;
        Self {
            order_base: order,
            command_index: 0,
        }
    }

    pub fn normal_tpsl(parent: OrderBase, children: Vec<OrderBase>) -> (Self, Vec<Self>) {
        let mut parent = Self::single(parent);
        parent.order_base.group_relation = OrderGroupRelation::NormalTpslParent;
        let id = parent.order_base.order_id;
        let children = children
            .into_iter()
            .map(|mut child| {
                child.status = SpotOrderStatus::Pending;
                child.group_relation = OrderGroupRelation::NormalTpslChild {
                    parent_order_id: id,
                };
                Self {
                    order_base: child,
                    command_index: 0,
                }
            })
            .collect();
        (parent, children)
    }

    pub fn from_record(order: OrderBase) -> Result<Self, EntityError> {
        Self::from_record_at(order, 0)
    }

    pub fn from_record_at(order: OrderBase, command_index: u32) -> Result<Self, EntityError> {
        validate_record(&order)?;
        Ok(Self {
            order_base: order,
            command_index,
        })
    }

    pub fn order_base(&self) -> &OrderBase {
        &self.order_base
    }
    pub fn status(&self) -> SpotOrderStatus {
        self.order_base.status
    }
    pub fn hold_requirement(&self) -> Result<CoinAmount, SpotAmountConversionError> {
        let o = self.order_base();
        if !matches!(
            o.status,
            SpotOrderStatus::Open | SpotOrderStatus::PartiallyFilled
        ) {
            return coin_amount(
                if o.side == OrderSide::Buy {
                    o.symbol.quote
                } else {
                    o.symbol.base
                },
                Decimal::ZERO,
            );
        }
        let amount = match o.side {
            OrderSide::Buy => buy_total_held(o)?,
            OrderSide::Sell => o.size,
        };
        coin_amount(
            if o.side == OrderSide::Buy {
                o.symbol.quote
            } else {
                o.symbol.base
            },
            amount,
        )
    }

    /// 校验订单作为 taker 参与撮合所需的单聚合事实。
    pub fn validate_matchable_as_taker(&self) -> Result<(), EntityError> {
        validate_matchable(&self.order_base)
    }

    /// 校验订单作为 maker 参与撮合所需的单聚合事实。
    pub fn validate_matchable_as_maker(&self) -> Result<(), EntityError> {
        validate_matchable(&self.order_base)?;
        if self.order_base.execution != PriceType::Limit {
            return Err(err("maker order must use limit execution"));
        }
        Ok(())
    }

    fn compute_transition_into(
        &self,
        metadata: &LogEntryMetadata,
        payload: SpotOrderV7Command,
        after: &mut Self,
    ) -> Result<(), EntityError> {
        let position = (metadata.lsn(), metadata.command_index());
        let timestamp = metadata.logical_ts();
        if position < (self.order_base.lsn, self.command_index) {
            return Err(err("order command LSN is older than the current LSN"));
        }
        if matches!(
            self.order_base.status,
            SpotOrderStatus::Filled | SpotOrderStatus::Canceled | SpotOrderStatus::Rejected
        ) {
            return Err(err("order is terminal"));
        }
        copy_order_base_into(&self.order_base, &mut after.order_base);
        after.command_index = position.1;
        let next = &mut after.order_base;
        match payload {
            SpotOrderV7Command::Create(_) => {
                Err(err("create cannot be applied to an existing order"))
            }
            SpotOrderV7Command::Freeze => {
                if self.status() != SpotOrderStatus::Pending {
                    return Err(err("order is not pending"));
                }
                let freeze_amount = self
                    .taker_freeze_amount()
                    .map_err(|error| err(error.message()))?;
                if next.side == OrderSide::Buy {
                    next.buy_quote_principal_frozen = next
                        .limit_px
                        .checked_mul(next.orig_size)
                        .ok_or_else(|| err("freeze principal overflow"))?;
                    next.buy_quote_fee_reserve_frozen = fee_reserve_target(&next)?;
                } else {
                    next.sell_base_principal_frozen = next.orig_size;
                    next.sell_base_principal_unfrozen = Decimal::ZERO;
                }
                next.status = SpotOrderStatus::Open;
                next.updated_at = timestamp;
                next.lsn = position.0;
                let _ = freeze_amount;
                Ok(())
            }
            SpotOrderV7Command::MatchedAsTaker {
                filled_size,
                quote_notional,
                quote_fee,
            } => {
                self.validate_matchable_as_taker()?;
                matched_order(
                    &self.order_base,
                    next,
                    filled_size,
                    quote_notional,
                    quote_fee,
                    position.0,
                    timestamp,
                    MatchRole::Taker,
                )
            }
            SpotOrderV7Command::MatchedAsMaker {
                filled_size,
                quote_notional,
                quote_fee,
            } => {
                self.validate_matchable_as_maker()?;
                matched_order(
                    &self.order_base,
                    next,
                    filled_size,
                    quote_notional,
                    quote_fee,
                    position.0,
                    timestamp,
                    MatchRole::Maker,
                )
            }
            SpotOrderV7Command::RejectedAsTaker => {
                self.validate_matchable_as_taker()?;
                if self.order_base.effective_tif() != OrderTif::Alo {
                    return Err(err("order cannot be rejected as ALO taker"));
                }
                next.status = SpotOrderStatus::Rejected;
                settle_terminal_unfreeze(next)?;
                next.updated_at = timestamp;
                next.lsn = position.0;
                Ok(())
            }
            SpotOrderV7Command::Modify {
                price,
                size,
                tif,
                cloid,
            } => {
                if !matches!(
                    self.status(),
                    SpotOrderStatus::Open | SpotOrderStatus::PartiallyFilled
                ) {
                    return Err(err("order is not modifiable"));
                }
                modified_order(&self.order_base, next, price, size, position.0, timestamp)?;
                if let Some(tif) = tif {
                    next.tif = tif;
                }
                if cloid.is_some() {
                    next.cloid = cloid;
                }
                apply_buy_modify_counters(&self.order_base, next)?;
                apply_sell_modify_counters(&self.order_base, next)?;
                Ok(())
            }
            SpotOrderV7Command::Cancel => {
                let was_pending = self.status() == SpotOrderStatus::Pending;
                next.status = SpotOrderStatus::Canceled;
                next.updated_at = timestamp;
                next.lsn = position.0;
                if was_pending {
                    next.size = Decimal::ZERO;
                } else {
                    settle_terminal_unfreeze(next)?;
                }
                Ok(())
            }
        }
    }
}

fn copy_order_base_into(source: &OrderBase, target: &mut OrderBase) {
    target.owner = source.owner;
    target.order_id = source.order_id;
    target.symbol = source.symbol;
    target.side = source.side;
    target.limit_px = source.limit_px;
    target.size = source.size;
    target.orig_size = source.orig_size;
    target.execution = source.execution;
    target.tif = source.tif;
    target.trigger = source.trigger;
    target.trigger_px = source.trigger_px;
    target.group_relation = source.group_relation;
    target.is_position_tpsl = source.is_position_tpsl;
    target.reduce_only = source.reduce_only;
    target.status = source.status;
    target.buy_quote_principal_frozen = source.buy_quote_principal_frozen;
    target.buy_quote_fee_reserve_bps = source.buy_quote_fee_reserve_bps;
    target.buy_quote_fee_reserve_frozen = source.buy_quote_fee_reserve_frozen;
    target.buy_quote_principal_paid = source.buy_quote_principal_paid;
    target.buy_quote_fee_reserve_paid = source.buy_quote_fee_reserve_paid;
    target.buy_quote_principal_unfrozen = source.buy_quote_principal_unfrozen;
    target.buy_quote_fee_reserve_unfrozen = source.buy_quote_fee_reserve_unfrozen;
    target.sell_quote_fee_paid = source.sell_quote_fee_paid;
    target.sell_base_principal_frozen = source.sell_base_principal_frozen;
    target.sell_base_principal_unfrozen = source.sell_base_principal_unfrozen;
    target.cloid = source.cloid;
    target.created_at = source.created_at;
    target.updated_at = source.updated_at;
    target.lsn = source.lsn;
}

impl common_entity::fsm_v3::FsmKernel for SpotOrderV7 {
    const MAX_FIELD_CHANGES: usize = Self::FIELD_COUNT as usize;
    fn write_changes(
        &self,
        after: &Self,
        event: &mut common_entity::ReplayableDomainEventV7<&common_entity::Bump>,
    ) -> Result<(), common_entity::ReplayErrorV7> {
        after.write_fields(Some(self), event)
    }

    type Command = SpotOrderV7Command;
    type Error = EntityError;

    fn event_type(command: &SpotOrderV7Command) -> u8 {
        command.event_type()
    }

    fn derive_transition_into_unchecked(
        &self,
        metadata: &LogEntryMetadata,
        command: SpotOrderV7Command,
        after: &mut Self,
    ) -> Result<(), EntityError> {
        self.compute_transition_into(metadata, command, after)
    }
}

#[derive(Clone, Copy)]
enum MatchRole {
    Taker,
    Maker,
}

fn matched_order(
    current: &OrderBase,
    next: &mut OrderBase,
    filled_size: Decimal,
    quote_notional: Decimal,
    quote_fee: Decimal,
    lsn: u64,
    timestamp: u64,
    role: MatchRole,
) -> Result<(), EntityError> {
    if filled_size < Decimal::ZERO
        || filled_size > current.size
        || (filled_size > Decimal::ZERO && quote_notional <= Decimal::ZERO)
        || quote_fee < Decimal::ZERO
    {
        return Err(err("invalid match facts"));
    }
    if matches!(role, MatchRole::Maker) && filled_size == Decimal::ZERO {
        return Err(err("maker fill must be greater than zero"));
    }

    let limit_notional = current
        .limit_px
        .checked_mul(filled_size)
        .ok_or_else(|| err("match notional overflow"))?;
    if (next.side == OrderSide::Buy && quote_notional > limit_notional)
        || (filled_size == Decimal::ZERO
            && (quote_notional != Decimal::ZERO || quote_fee != Decimal::ZERO))
    {
        return Err(err("match notional exceeds buy limit principal"));
    }
    next.size = next
        .size
        .checked_sub(filled_size)
        .ok_or_else(|| err("size underflow"))?;
    if next.side == OrderSide::Buy {
        next.buy_quote_principal_paid = next
            .buy_quote_principal_paid
            .checked_add(quote_notional)
            .ok_or_else(|| err("principal paid overflow"))?;
        next.buy_quote_fee_reserve_paid = next
            .buy_quote_fee_reserve_paid
            .checked_add(quote_fee)
            .ok_or_else(|| err("fee overflow"))?;
        if next.buy_quote_fee_reserve_paid > next.buy_quote_fee_reserve_frozen {
            return Err(err("fee exceeds reserve"));
        }
    } else {
        next.sell_quote_fee_paid = next
            .sell_quote_fee_paid
            .checked_add(quote_fee)
            .ok_or_else(|| err("sell fee overflow"))?;
    }
    next.status = if next.size == Decimal::ZERO {
        SpotOrderStatus::Filled
    } else {
        match role {
            MatchRole::Maker => SpotOrderStatus::PartiallyFilled,
            MatchRole::Taker if filled_size == Decimal::ZERO => {
                if current.effective_tif() == OrderTif::Ioc {
                    SpotOrderStatus::Rejected
                } else {
                    current.status
                }
            }
            MatchRole::Taker if current.effective_tif() == OrderTif::Ioc => {
                SpotOrderStatus::Canceled
            }
            MatchRole::Taker => SpotOrderStatus::PartiallyFilled,
        }
    };
    if matches!(
        next.status,
        SpotOrderStatus::Filled | SpotOrderStatus::Canceled | SpotOrderStatus::Rejected
    ) {
        settle_terminal_unfreeze(next)?;
    }
    next.updated_at = timestamp;
    next.lsn = lsn;
    Ok(())
}

fn modified_order(
    current: &OrderBase,
    next: &mut OrderBase,
    price: Decimal,
    size: Decimal,
    lsn: u64,
    timestamp: u64,
) -> Result<(), EntityError> {
    let filled = current
        .orig_size
        .checked_sub(current.size)
        .ok_or_else(|| err("invalid filled size"))?;
    if price <= Decimal::ZERO || size <= Decimal::ZERO || size < filled {
        return Err(err("invalid modified order"));
    }
    next.limit_px = price;
    next.orig_size = size;
    next.size = size
        .checked_sub(filled)
        .ok_or_else(|| err("size overflow"))?;
    next.updated_at = timestamp;
    next.lsn = lsn;
    Ok(())
}

impl SpotOrderV7 {
    pub const FIELD_COUNT: u16 = 30;
    fn from_view(
        event: &common_entity::ReplayableDomainEventViewV7<'_>,
        previous: Option<Self>,
        id: u64,
    ) -> Result<Self, common_entity::ReplayErrorV7> {
        use common_entity::ReplayErrorV7::InvalidValue;

        use crate::account::coin::Coin;
        let mut record = previous.map(|order| order.order_base).unwrap_or_default();
        let coin = |index: u32| {
            [
                Coin::BTC,
                Coin::ETH,
                Coin::USDT,
                Coin::USDC,
                Coin::USD,
                Coin::JPY,
                Coin::SOL,
            ]
            .into_iter()
            .find(|coin| coin.index() == index)
            .ok_or(InvalidValue)
        };
        if previous.is_none()
            && (!event.is_created()
                || !event.is_dense()
                || event.field_change_count() != Self::FIELD_COUNT as usize)
        {
            return Err(InvalidValue);
        }
        if let Some(before) = previous {
            if !event.is_updated() || !event.verify_version(before.version()) {
                return Err(InvalidValue);
            }
        }
        if event.entity_id.to_native() != id || event.entity_type != <Self as Entity>::entity_type()
        {
            return Err(InvalidValue);
        }
        let mut symbol_id = record.symbol.id();
        let mut base = record.symbol.base;
        let mut quote = record.symbol.quote;
        let decimal = |v: u128| Decimal::deserialize(v.to_le_bytes());
        let mut seen = 0u32;
        for field in event.iter() {
            let key = field.field_id();
            if key > Self::FIELD_COUNT || seen & (1 << key) != 0 {
                return Err(InvalidValue);
            }
            seen |= 1 << key;
            match key {
                1 => {
                    record.owner = common_entity::PartyId::new(event.required_str_field(key)?)
                        .map_err(|_| InvalidValue)?
                }
                2 => record.order_id = event.required_u64_field(key)?,
                3 => symbol_id = event.required_u32_field(key)?,
                4 => {
                    record.side = match event.required_u32_field(key)? {
                        0 => OrderSide::Buy,
                        1 => OrderSide::Sell,
                        _ => return Err(InvalidValue),
                    }
                }
                5 => record.limit_px = decimal(event.required_u128_field(key)?),
                6 => record.size = decimal(event.required_u128_field(key)?),
                7 => record.orig_size = decimal(event.required_u128_field(key)?),
                8 => {
                    record.execution = match event.required_u32_field(key)? {
                        0 => PriceType::Limit,
                        1 => PriceType::Market,
                        _ => return Err(InvalidValue),
                    }
                }
                9 => {
                    record.tif = match event.required_u32_field(key)? {
                        0 => OrderTif::Gtc,
                        1 => OrderTif::Ioc,
                        2 => OrderTif::Alo,
                        _ => return Err(InvalidValue),
                    }
                }
                10 => {
                    record.trigger = match event.required_u32_field(key)? {
                        0 => OrderTrigger::None,
                        1 => OrderTrigger::TakeProfit,
                        2 => OrderTrigger::StopLoss,
                        _ => return Err(InvalidValue),
                    }
                }
                11 => record.trigger_px = field.u128_values()?.1.map(decimal),
                12 => {
                    record.group_relation = match event.required_u128_field(key)? {
                        0 => OrderGroupRelation::Standalone,
                        1 => OrderGroupRelation::NormalTpslParent,
                        v => OrderGroupRelation::NormalTpslChild {
                            parent_order_id: u64::try_from(v.saturating_sub(2))
                                .map_err(|_| InvalidValue)?,
                        },
                    }
                }
                13 => record.is_position_tpsl = event.required_bool_field(key)?,
                14 => record.reduce_only = event.required_bool_field(key)?,
                15 => {
                    record.status = match event.required_u32_field(key)? {
                        0 => SpotOrderStatus::Pending,
                        1 => SpotOrderStatus::Open,
                        2 => SpotOrderStatus::PartiallyFilled,
                        3 => SpotOrderStatus::Filled,
                        4 => SpotOrderStatus::Canceled,
                        5 => SpotOrderStatus::Rejected,
                        _ => return Err(InvalidValue),
                    }
                }
                16 => record.buy_quote_principal_frozen = decimal(event.required_u128_field(key)?),
                17 => record.buy_quote_fee_reserve_bps = event.required_u64_field(key)?,
                18 => {
                    record.buy_quote_fee_reserve_frozen = decimal(event.required_u128_field(key)?)
                }
                19 => record.buy_quote_principal_paid = decimal(event.required_u128_field(key)?),
                20 => record.buy_quote_fee_reserve_paid = decimal(event.required_u128_field(key)?),
                21 => {
                    record.buy_quote_principal_unfrozen = decimal(event.required_u128_field(key)?)
                }
                22 => {
                    record.buy_quote_fee_reserve_unfrozen = decimal(event.required_u128_field(key)?)
                }
                23 => record.sell_quote_fee_paid = decimal(event.required_u128_field(key)?),
                24 => record.sell_base_principal_frozen = decimal(event.required_u128_field(key)?),
                25 => {
                    record.sell_base_principal_unfrozen = decimal(event.required_u128_field(key)?)
                }
                26 => {
                    record.cloid = field
                        .bytes_values()?
                        .1
                        .map(|v| {
                            v.try_into()
                                .map(Cloid::from_bytes)
                                .map_err(|_| InvalidValue)
                        })
                        .transpose()?
                }
                27 => record.created_at = event.required_u64_field(key)?,
                28 => record.updated_at = event.required_u64_field(key)?,
                29 => base = coin(event.required_u32_field(key)?)?,
                30 => quote = coin(event.required_u32_field(key)?)?,
                _ => return Err(InvalidValue),
            }
        }
        if record.order_id != id {
            return Err(InvalidValue);
        }
        record.symbol = crate::account::symbol::Symbol::new(symbol_id, base, quote);
        record.lsn = event.lsn.to_native();
        Self::from_record_at(record, event.command_index.to_native()).map_err(|_| InvalidValue)
    }
    fn write_fields(
        &self,
        before: Option<&Self>,
        event: &mut common_entity::ReplayableDomainEventV7<&common_entity::Bump>,
    ) -> Result<(), common_entity::ReplayErrorV7> {
        if before.is_none_or(|old| old.order_base.owner != self.order_base.owner) {
            event.add_str(
                1,
                before.map(|old| old.order_base.owner.as_str()),
                Some(self.order_base.owner.as_str()),
            )?;
        }
        if before.is_none_or(|old| old.order_base.order_id != self.order_base.order_id) {
            event.add_u64(
                2,
                before.map(|old| old.order_base.order_id),
                Some(self.order_base.order_id),
            )?;
        }
        if before.is_none_or(|old| old.order_base.symbol != self.order_base.symbol) {
            event.add_u32(
                3,
                before.map(|old| old.order_base.symbol.id()),
                Some(self.order_base.symbol.id()),
            )?;
        }
        if before.is_none_or(|old| old.order_base.side != self.order_base.side) {
            event.add_u32(
                4,
                before.map(|old| old.order_base.side as u32),
                Some(self.order_base.side as u32),
            )?;
        }
        if before.is_none_or(|old| old.order_base.limit_px != self.order_base.limit_px) {
            event.add_u128(
                5,
                before.map(|old| u128::from_le_bytes(old.order_base.limit_px.serialize())),
                Some(u128::from_le_bytes(self.order_base.limit_px.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.order_base.size != self.order_base.size) {
            event.add_u128(
                6,
                before.map(|old| u128::from_le_bytes(old.order_base.size.serialize())),
                Some(u128::from_le_bytes(self.order_base.size.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.order_base.orig_size != self.order_base.orig_size) {
            event.add_u128(
                7,
                before.map(|old| u128::from_le_bytes(old.order_base.orig_size.serialize())),
                Some(u128::from_le_bytes(self.order_base.orig_size.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.order_base.execution != self.order_base.execution) {
            event.add_u32(
                8,
                before.map(|old| old.order_base.execution as u32),
                Some(self.order_base.execution as u32),
            )?;
        }
        if before.is_none_or(|old| old.order_base.tif != self.order_base.tif) {
            event.add_u32(
                9,
                before.map(|old| old.order_base.tif as u32),
                Some(self.order_base.tif as u32),
            )?;
        }
        if before.is_none_or(|old| old.order_base.trigger != self.order_base.trigger) {
            event.add_u32(
                10,
                before.map(|old| old.order_base.trigger as u32),
                Some(self.order_base.trigger as u32),
            )?;
        }
        if before.is_none_or(|old| old.order_base.trigger_px != self.order_base.trigger_px) {
            event.add_u128(
                11,
                before.and_then(|old| {
                    old.order_base
                        .trigger_px
                        .map(|value| u128::from_le_bytes(value.serialize()))
                }),
                self.order_base
                    .trigger_px
                    .map(|value| u128::from_le_bytes(value.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.order_base.group_relation != self.order_base.group_relation)
        {
            event.add_u128(
                12,
                before.map(|old| match old.order_base.group_relation {
                    crate::common::order_primitives::OrderGroupRelation::Standalone => 0,
                    crate::common::order_primitives::OrderGroupRelation::NormalTpslParent => 1,
                    crate::common::order_primitives::OrderGroupRelation::NormalTpslChild {
                        parent_order_id,
                    } => u128::from(parent_order_id) + 2,
                }),
                Some(match self.order_base.group_relation {
                    crate::common::order_primitives::OrderGroupRelation::Standalone => 0,
                    crate::common::order_primitives::OrderGroupRelation::NormalTpslParent => 1,
                    crate::common::order_primitives::OrderGroupRelation::NormalTpslChild {
                        parent_order_id,
                    } => u128::from(parent_order_id) + 2,
                }),
            )?;
        }
        if before
            .is_none_or(|old| old.order_base.is_position_tpsl != self.order_base.is_position_tpsl)
        {
            event.add_bool(
                13,
                before.map(|old| old.order_base.is_position_tpsl),
                Some(self.order_base.is_position_tpsl),
            )?;
        }
        if before.is_none_or(|old| old.order_base.reduce_only != self.order_base.reduce_only) {
            event.add_bool(
                14,
                before.map(|old| old.order_base.reduce_only),
                Some(self.order_base.reduce_only),
            )?;
        }
        if before.is_none_or(|old| old.order_base.status != self.order_base.status) {
            event.add_u32(
                15,
                before.map(|old| old.order_base.status as u32),
                Some(self.order_base.status as u32),
            )?;
        }
        if before.is_none_or(|old| {
            old.order_base.buy_quote_principal_frozen != self.order_base.buy_quote_principal_frozen
        }) {
            event.add_u128(
                16,
                before.map(|old| {
                    u128::from_le_bytes(old.order_base.buy_quote_principal_frozen.serialize())
                }),
                Some(u128::from_le_bytes(
                    self.order_base.buy_quote_principal_frozen.serialize(),
                )),
            )?;
        }
        if before.is_none_or(|old| {
            old.order_base.buy_quote_fee_reserve_bps != self.order_base.buy_quote_fee_reserve_bps
        }) {
            event.add_u64(
                17,
                before.map(|old| old.order_base.buy_quote_fee_reserve_bps),
                Some(self.order_base.buy_quote_fee_reserve_bps),
            )?;
        }
        if before.is_none_or(|old| {
            old.order_base.buy_quote_fee_reserve_frozen
                != self.order_base.buy_quote_fee_reserve_frozen
        }) {
            event.add_u128(
                18,
                before.map(|old| {
                    u128::from_le_bytes(old.order_base.buy_quote_fee_reserve_frozen.serialize())
                }),
                Some(u128::from_le_bytes(
                    self.order_base.buy_quote_fee_reserve_frozen.serialize(),
                )),
            )?;
        }
        if before.is_none_or(|old| {
            old.order_base.buy_quote_principal_paid != self.order_base.buy_quote_principal_paid
        }) {
            event.add_u128(
                19,
                before.map(|old| {
                    u128::from_le_bytes(old.order_base.buy_quote_principal_paid.serialize())
                }),
                Some(u128::from_le_bytes(
                    self.order_base.buy_quote_principal_paid.serialize(),
                )),
            )?;
        }
        if before.is_none_or(|old| {
            old.order_base.buy_quote_fee_reserve_paid != self.order_base.buy_quote_fee_reserve_paid
        }) {
            event.add_u128(
                20,
                before.map(|old| {
                    u128::from_le_bytes(old.order_base.buy_quote_fee_reserve_paid.serialize())
                }),
                Some(u128::from_le_bytes(
                    self.order_base.buy_quote_fee_reserve_paid.serialize(),
                )),
            )?;
        }
        if before.is_none_or(|old| {
            old.order_base.buy_quote_principal_unfrozen
                != self.order_base.buy_quote_principal_unfrozen
        }) {
            event.add_u128(
                21,
                before.map(|old| {
                    u128::from_le_bytes(old.order_base.buy_quote_principal_unfrozen.serialize())
                }),
                Some(u128::from_le_bytes(
                    self.order_base.buy_quote_principal_unfrozen.serialize(),
                )),
            )?;
        }
        if before.is_none_or(|old| {
            old.order_base.buy_quote_fee_reserve_unfrozen
                != self.order_base.buy_quote_fee_reserve_unfrozen
        }) {
            event.add_u128(
                22,
                before.map(|old| {
                    u128::from_le_bytes(old.order_base.buy_quote_fee_reserve_unfrozen.serialize())
                }),
                Some(u128::from_le_bytes(
                    self.order_base.buy_quote_fee_reserve_unfrozen.serialize(),
                )),
            )?;
        }
        if before.is_none_or(|old| {
            old.order_base.sell_quote_fee_paid != self.order_base.sell_quote_fee_paid
        }) {
            event.add_u128(
                23,
                before
                    .map(|old| u128::from_le_bytes(old.order_base.sell_quote_fee_paid.serialize())),
                Some(u128::from_le_bytes(
                    self.order_base.sell_quote_fee_paid.serialize(),
                )),
            )?;
        }
        if before.is_none_or(|old| {
            old.order_base.sell_base_principal_frozen != self.order_base.sell_base_principal_frozen
        }) {
            event.add_u128(
                24,
                before.map(|old| {
                    u128::from_le_bytes(old.order_base.sell_base_principal_frozen.serialize())
                }),
                Some(u128::from_le_bytes(
                    self.order_base.sell_base_principal_frozen.serialize(),
                )),
            )?;
        }
        if before.is_none_or(|old| {
            old.order_base.sell_base_principal_unfrozen
                != self.order_base.sell_base_principal_unfrozen
        }) {
            event.add_u128(
                25,
                before.map(|old| {
                    u128::from_le_bytes(old.order_base.sell_base_principal_unfrozen.serialize())
                }),
                Some(u128::from_le_bytes(
                    self.order_base.sell_base_principal_unfrozen.serialize(),
                )),
            )?;
        }
        if before.is_none_or(|old| old.order_base.cloid != self.order_base.cloid) {
            event.add_bytes(
                26,
                before.and_then(|old| {
                    old.order_base
                        .cloid
                        .as_ref()
                        .map(|value| value.as_bytes().as_slice())
                }),
                self.order_base
                    .cloid
                    .as_ref()
                    .map(|value| value.as_bytes().as_slice()),
            )?;
        }
        if before.is_none_or(|old| old.order_base.created_at != self.order_base.created_at) {
            event.add_u64(
                27,
                before.map(|old| old.order_base.created_at),
                Some(self.order_base.created_at),
            )?;
        }
        if before.is_none_or(|old| old.order_base.updated_at != self.order_base.updated_at) {
            event.add_u64(
                28,
                before.map(|old| old.order_base.updated_at),
                Some(self.order_base.updated_at),
            )?;
        }

        if before.is_none_or(|old| old.order_base.symbol.base != self.order_base.symbol.base) {
            event.add_u32(
                29,
                before.map(|old| old.order_base.symbol.base.index()),
                Some(self.order_base.symbol.base.index()),
            )?;
        }
        if before.is_none_or(|old| old.order_base.symbol.quote != self.order_base.symbol.quote) {
            event.add_u32(
                30,
                before.map(|old| old.order_base.symbol.quote.index()),
                Some(self.order_base.symbol.quote.index()),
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

impl Entity for SpotOrderV7 {
    fn entity_id(&self) -> u64 {
        self.order_base.order_id
    }
    fn is_derived() -> bool {
        false
    }
    fn entity_type() -> u8 {
        16
    }
    fn lsn(&self) -> u64 {
        self.order_base.lsn
    }
    fn command_index(&self) -> u32 {
        self.command_index
    }
    fn four_color_archetype() -> common_entity::FourColorArchetype {
        common_entity::FourColorArchetype::MomentInterval
    }
    fn mutation_model() -> common_entity::EntityMutationModel {
        common_entity::EntityMutationModel::VersionedMutable
    }
    fn aggregate_role() -> common_entity::AggregateRole {
        common_entity::AggregateRole::AggregateRoot
    }

    fn owner_id(&self) -> common_entity::PartyId {
        self.order_base.owner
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

impl SpotOrderV7 {
    pub fn partition(&self) -> u8 {
        self.order_base.symbol.base.index() as u8
    }
}

impl LobOrder for SpotOrderV7 {
    type Side = OrderSide;
    fn entity_type() -> u8 {
        <Self as Entity>::entity_type()
    }
    fn entity_id(&self) -> u64 {
        self.order_base.order_id
    }
    fn symbol(&self) -> crate::account::symbol::Symbol {
        self.order_base.symbol
    }
    fn side(&self) -> Self::Side {
        self.order_base.side
    }
    fn is_buy_side(side: Self::Side) -> bool {
        side == OrderSide::Buy
    }
    fn px(&self) -> Decimal {
        self.order_base.limit_px
    }
    fn orig_size(&self) -> Decimal {
        self.order_base.orig_size
    }
    fn size(&self) -> Decimal {
        self.order_base.size
    }
    fn created_at(&self) -> u64 {
        self.order_base.created_at
    }
    fn entity_ver(&self) -> u64 {
        self.order_base.lsn
    }
    fn is_active(&self) -> bool {
        matches!(
            self.status(),
            SpotOrderStatus::Pending | SpotOrderStatus::Open | SpotOrderStatus::PartiallyFilled
        ) && self.order_base.size > Decimal::ZERO
    }
    fn entity_command_index(&self) -> u32 {
        self.command_index
    }
    fn from_replay_event(
        event: &common_entity::ReplayableDomainEventViewV7,
        id: u64,
    ) -> Result<Self, lob_repo_v2::LobError> {
        Self::from_view(event, None, id).map_err(|e| lob_repo_v2::LobError::Event(e.to_string()))
    }
    fn apply_replay_event(
        self,
        event: &common_entity::ReplayableDomainEventViewV7,
    ) -> Result<Self, lob_repo_v2::LobError> {
        Self::from_view(event, Some(self), self.order_base.order_id)
            .map_err(|e| lob_repo_v2::LobError::Event(e.to_string()))
    }
}

fn err(s: &'static str) -> EntityError {
    EntityError::Static(s)
}
fn validate_record(o: &OrderBase) -> Result<(), EntityError> {
    if o.order_id == 0
        || !o.has_consistent_execution_facts()
        || o.orig_size <= Decimal::ZERO
        || o.size < Decimal::ZERO
        || o.size > o.orig_size
        || o.limit_px <= Decimal::ZERO
        || [
            o.buy_quote_fee_reserve_frozen,
            o.buy_quote_fee_reserve_paid,
            o.buy_quote_principal_frozen,
            o.buy_quote_principal_paid,
            o.buy_quote_principal_unfrozen,
            o.buy_quote_fee_reserve_unfrozen,
            o.sell_quote_fee_paid,
            o.sell_base_principal_frozen,
            o.sell_base_principal_unfrozen,
        ]
        .into_iter()
        .any(|amount| amount < Decimal::ZERO)
    {
        return Err(err("invalid order facts"));
    }
    let principal_accounted = o
        .buy_quote_principal_paid
        .checked_add(o.buy_quote_principal_unfrozen)
        .ok_or_else(|| err("principal accounting overflow"))?;
    let fee_accounted = o
        .buy_quote_fee_reserve_paid
        .checked_add(o.buy_quote_fee_reserve_unfrozen)
        .ok_or_else(|| err("fee accounting overflow"))?;
    if principal_accounted > o.buy_quote_principal_frozen
        || fee_accounted > o.buy_quote_fee_reserve_frozen
    {
        return Err(err("buy fund classification exceeds frozen amount"));
    }
    if o.side == OrderSide::Sell
        && (o.buy_quote_fee_reserve_bps != 0
            || o.buy_quote_principal_frozen != Decimal::ZERO
            || o.buy_quote_fee_reserve_frozen != Decimal::ZERO
            || o.buy_quote_principal_paid != Decimal::ZERO
            || o.buy_quote_fee_reserve_paid != Decimal::ZERO
            || o.buy_quote_principal_unfrozen != Decimal::ZERO
            || o.buy_quote_fee_reserve_unfrozen != Decimal::ZERO)
    {
        return Err(err("sell order contains buy fund facts"));
    }
    let sell_filled = o
        .orig_size
        .checked_sub(o.size)
        .ok_or_else(|| err("sell fill underflow"))?;
    if o.side == OrderSide::Buy
        && (o.sell_base_principal_frozen != Decimal::ZERO
            || o.sell_base_principal_unfrozen != Decimal::ZERO)
    {
        return Err(err("buy order contains sell fund facts"));
    }
    if o.side == OrderSide::Sell {
        let accounted = sell_filled
            .checked_add(o.sell_base_principal_unfrozen)
            .and_then(|v| {
                v.checked_add(
                    o.sell_base_principal_frozen
                        .checked_sub(sell_filled)
                        .and_then(|v| v.checked_sub(o.sell_base_principal_unfrozen))?,
                )
            })
            .ok_or_else(|| err("sell funds conservation overflow"))?;
        if accounted != o.sell_base_principal_frozen {
            return Err(err("sell funds are not conserved"));
        }
        if matches!(
            o.status,
            SpotOrderStatus::Filled | SpotOrderStatus::Canceled | SpotOrderStatus::Rejected
        ) && o.sell_base_principal_frozen != sell_filled + o.sell_base_principal_unfrozen
        {
            return Err(err("terminal sell funds are not conserved"));
        }
    }
    if matches!(
        o.status,
        SpotOrderStatus::Filled | SpotOrderStatus::Canceled | SpotOrderStatus::Rejected
    ) && o.side == OrderSide::Buy
        && (principal_accounted != o.buy_quote_principal_frozen
            || fee_accounted != o.buy_quote_fee_reserve_frozen)
    {
        return Err(err("terminal buy funds are not conserved"));
    }
    Ok(())
}
fn validate_matchable(o: &OrderBase) -> Result<(), EntityError> {
    validate_record(o)?;
    if !matches!(
        o.status,
        SpotOrderStatus::Open | SpotOrderStatus::PartiallyFilled
    ) || o.size <= Decimal::ZERO
    {
        return Err(err("order is not matchable"));
    }
    Ok(())
}
fn coin_amount(
    coin: crate::account::coin::Coin,
    amount: Decimal,
) -> Result<CoinAmount, SpotAmountConversionError> {
    CoinAmount::new(coin, amount)
        .map_err(|_: CoinAmountError| SpotAmountConversionError::InexactConversion)
}

fn apply_buy_modify_counters(before: &OrderBase, next: &mut OrderBase) -> Result<(), EntityError> {
    if next.side != OrderSide::Buy {
        return Ok(());
    }
    let principal_target = next
        .limit_px
        .checked_mul(next.size)
        .ok_or_else(|| err("principal target overflow"))?;
    let principal_held = before
        .buy_quote_principal_frozen
        .checked_sub(before.buy_quote_principal_paid)
        .and_then(|v| v.checked_sub(before.buy_quote_principal_unfrozen))
        .filter(|v| *v >= Decimal::ZERO)
        .ok_or_else(|| err("invalid principal classification"))?;
    adjust_counter(
        principal_held,
        principal_target,
        &mut next.buy_quote_principal_frozen,
        &mut next.buy_quote_principal_unfrozen,
        ("principal freeze overflow", "principal unfreeze overflow"),
    )?;
    let fee_target = fee_reserve_target(next)?;
    let fee_held = before
        .buy_quote_fee_reserve_frozen
        .checked_sub(before.buy_quote_fee_reserve_paid)
        .and_then(|v| v.checked_sub(before.buy_quote_fee_reserve_unfrozen))
        .filter(|v| *v >= Decimal::ZERO)
        .ok_or_else(|| err("invalid fee classification"))?;
    adjust_counter(
        fee_held,
        fee_target,
        &mut next.buy_quote_fee_reserve_frozen,
        &mut next.buy_quote_fee_reserve_unfrozen,
        ("fee freeze overflow", "fee unfreeze overflow"),
    )?;
    Ok(())
}

fn apply_sell_modify_counters(before: &OrderBase, next: &mut OrderBase) -> Result<(), EntityError> {
    if next.side != OrderSide::Sell {
        return Ok(());
    }
    let filled = before
        .orig_size
        .checked_sub(before.size)
        .ok_or_else(|| err("invalid filled size"))?;
    let current = before
        .sell_base_principal_frozen
        .checked_sub(filled)
        .and_then(|v| v.checked_sub(before.sell_base_principal_unfrozen))
        .filter(|v| *v >= Decimal::ZERO)
        .ok_or_else(|| err("invalid sell principal classification"))?;
    adjust_counter(
        current,
        next.size,
        &mut next.sell_base_principal_frozen,
        &mut next.sell_base_principal_unfrozen,
        (
            "sell principal freeze overflow",
            "sell principal unfreeze overflow",
        ),
    )
}

fn adjust_counter(
    current: Decimal,
    target: Decimal,
    frozen: &mut Decimal,
    unfrozen: &mut Decimal,
    overflow: (&'static str, &'static str),
) -> Result<(), EntityError> {
    if target > current {
        *frozen = frozen
            .checked_add(target - current)
            .ok_or_else(|| err(overflow.0))?;
    } else if target < current {
        *unfrozen = unfrozen
            .checked_add(current - target)
            .ok_or_else(|| err(overflow.1))?;
    }
    Ok(())
}

fn fee_reserve_target(order: &OrderBase) -> Result<Decimal, EntityError> {
    order
        .limit_px
        .checked_mul(order.size)
        .and_then(|v| v.checked_mul(Decimal::from(order.buy_quote_fee_reserve_bps)))
        .and_then(|v| v.checked_div(Decimal::from(10_000u64)))
        .map(|v| {
            v.round_dp_with_strategy(
                order.symbol.quote.scale(),
                rust_decimal::RoundingStrategy::ToPositiveInfinity,
            )
        })
        .ok_or_else(|| err("fee reserve target overflow"))
}

pub(super) fn buy_total_held(order: &OrderBase) -> Result<Decimal, SpotAmountConversionError> {
    let principal_held = order
        .buy_quote_principal_frozen
        .checked_sub(order.buy_quote_principal_paid)
        .and_then(|amount| amount.checked_sub(order.buy_quote_principal_unfrozen))
        .ok_or(SpotAmountConversionError::ArithmeticOverflow)?;
    let fee_held = order
        .buy_quote_fee_reserve_frozen
        .checked_sub(order.buy_quote_fee_reserve_paid)
        .and_then(|amount| amount.checked_sub(order.buy_quote_fee_reserve_unfrozen))
        .ok_or(SpotAmountConversionError::ArithmeticOverflow)?;
    principal_held
        .checked_add(fee_held)
        .ok_or(SpotAmountConversionError::ArithmeticOverflow)
}

fn settle_terminal_unfreeze(next: &mut OrderBase) -> Result<(), EntityError> {
    if next.side == OrderSide::Sell {
        if next.status != SpotOrderStatus::Filled {
            let filled = next
                .orig_size
                .checked_sub(next.size)
                .ok_or_else(|| err("sell fill underflow"))?;
            let release = next
                .sell_base_principal_frozen
                .checked_sub(filled)
                .and_then(|v| v.checked_sub(next.sell_base_principal_unfrozen))
                .filter(|v| *v >= Decimal::ZERO)
                .ok_or_else(|| err("sell principal classification exceeds frozen principal"))?;
            next.sell_base_principal_unfrozen = next
                .sell_base_principal_unfrozen
                .checked_add(release)
                .ok_or_else(|| err("sell unfreeze overflow"))?;
        }
        return Ok(());
    }
    if next.side != OrderSide::Buy {
        return Ok(());
    }
    let principal_accounted = next
        .buy_quote_principal_paid
        .checked_add(next.buy_quote_principal_unfrozen)
        .ok_or_else(|| err("principal accounting overflow"))?;
    let principal_release = next
        .buy_quote_principal_frozen
        .checked_sub(principal_accounted)
        .filter(|amount| *amount >= Decimal::ZERO)
        .ok_or_else(|| err("buy principal classification exceeds frozen principal"))?;
    next.buy_quote_principal_unfrozen = next
        .buy_quote_principal_unfrozen
        .checked_add(principal_release)
        .ok_or_else(|| err("principal unfreeze overflow"))?;

    let fee_accounted = next
        .buy_quote_fee_reserve_paid
        .checked_add(next.buy_quote_fee_reserve_unfrozen)
        .ok_or_else(|| err("fee accounting overflow"))?;
    let fee_unfreeze = next
        .buy_quote_fee_reserve_frozen
        .checked_sub(fee_accounted)
        .filter(|amount| *amount >= Decimal::ZERO)
        .ok_or_else(|| err("fee classification exceeds reserve"))?;
    next.buy_quote_fee_reserve_unfrozen = next
        .buy_quote_fee_reserve_unfrozen
        .checked_add(fee_unfreeze)
        .ok_or_else(|| err("fee unfreeze overflow"))?;
    validate_terminal_buy_conservation(next)
}

fn validate_terminal_buy_conservation(order: &OrderBase) -> Result<(), EntityError> {
    let remainder = order
        .buy_quote_principal_frozen
        .checked_add(order.buy_quote_fee_reserve_frozen)
        .and_then(|amount| amount.checked_sub(order.buy_quote_fee_reserve_paid))
        .and_then(|amount| amount.checked_sub(order.buy_quote_principal_paid))
        .and_then(|amount| amount.checked_sub(order.buy_quote_principal_unfrozen))
        .and_then(|amount| amount.checked_sub(order.buy_quote_fee_reserve_unfrozen))
        .ok_or_else(|| err("buy funds conservation overflow"))?;
    if remainder != Decimal::ZERO {
        return Err(err("terminal buy funds are not conserved"));
    }
    Ok(())
}
