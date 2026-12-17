use common_entity::{AggregateRole, Entity, FinancialClassification, FourColorArchetype};
use lob_repo_v2::LobError;
use lob_repo_v2::lob::LobOrder;
use rust_decimal::Decimal;
use thiserror::Error;

use crate::OrderSide;
use crate::entity::common::InlineId;

const HYPERLIQUID_PERP_ORDER_ENTITY_TYPE: u8 = 9;

// /// Hyperliquid perp 订单方向。
// #[derive(Debug, Clone, Copy, PartialEq, Eq)]
// pub enum HyperliquidPerpOrderSide {
//     /// 买入或做多方向。
//     Buy,
//     /// 卖出或做空方向。
//     Sell,
// }
//
// impl HyperliquidPerpOrderSide {
//     pub const fn as_str(self) -> &'static str {
//         match self {
//             Self::Buy => "buy",
//             Self::Sell => "sell",
//         }
//     }
// }

/// Hyperliquid perp 订单执行方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HyperliquidPerpOrderExecution {
    /// 市价意图。adapter 可映射为 IOC + 激进限价。
    Market {
        /// 市价意图使用的激进价格，用于撮合价格比较。
        aggressive_price: u64,
    },
    /// 限价意图。
    Limit {
        /// 委托价格。
        price: u64,
    },
}

impl HyperliquidPerpOrderExecution {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Market { .. } => "market",
            Self::Limit { .. } => "limit",
        }
    }

    /// 返回限价价格；市价意图没有稳定 maker 限价。
    pub const fn limit_price(self) -> Option<u64> {
        match self {
            Self::Market { .. } => None,
            Self::Limit { price } => Some(price),
        }
    }

    /// 返回撮合时可比较的订单价格。
    pub const fn order_price(self) -> u64 {
        match self {
            Self::Market { aggressive_price } => aggressive_price,
            Self::Limit { price } => price,
        }
    }
}

/// Hyperliquid perp 限价订单有效方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HyperliquidPerpOrderTimeInForce {
    /// 一直有效，直到成交或取消。
    Gtc,
    /// 立即成交，剩余取消。
    Ioc,
    /// 只做 Maker，若会立即吃单则拒绝。
    Alo,
}

impl HyperliquidPerpOrderTimeInForce {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Gtc => "gtc",
            Self::Ioc => "ioc",
            Self::Alo => "alo",
        }
    }
}

/// 已进入执行流程的 Hyperliquid perp 订单生命周期状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HyperliquidPerpOrderStatus {
    /// 订单已进入执行流程，尚未成交。
    Open,
    /// 订单已部分成交。
    PartiallyFilled,
    /// 订单已完全成交。
    Filled,
    /// 订单已取消。
    Canceled,
    /// 订单提交时被拒绝。
    Rejected,
}

impl HyperliquidPerpOrderStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::PartiallyFilled => "partially_filled",
            Self::Filled => "filled",
            Self::Canceled => "canceled",
            Self::Rejected => "rejected",
        }
    }
}

/// 创建 Hyperliquid perp 订单所需的已校验业务输入。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceHyperliquidPerpOrderInput {
    /// Hyperliquid 原生 perp `oid`。
    pub order_id: u64,
    /// Hyperliquid perp asset 编号。
    pub asset: u32,
    /// 订单所属账户 ID。
    pub account_id: String,
    /// 合约展示名，例如 `BTC-PERP`。
    pub symbol: String,
    /// 买卖方向。
    pub side: OrderSide,
    /// 执行方式。
    pub execution: HyperliquidPerpOrderExecution,
    /// 限价订单有效方式。
    pub time_in_force: HyperliquidPerpOrderTimeInForce,
    /// 合约数量。
    pub qty: u64,
    /// Hyperliquid `cloid`，客户端自定义订单 ID。
    pub client_order_id: Option<String>,
    /// 若订单来源于强平流程，则携带强平会话 ID。
    pub liquidation_id: Option<String>,
    /// 本次普通下单的仓位业务意图。
    pub intent: PlaceHyperliquidPerpOrderIntent,
}

/// Hyperliquid perp 普通下单的仓位业务意图。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaceHyperliquidPerpOrderIntent {
    /// 当前无仓位，本次建立新仓位，需要新增保证金冻结。
    OpenPosition {
        /// 保证金资产 ID。
        margin_asset_id: String,
        /// 保证金余额实体 ID。
        margin_balance_entity_id: String,
        /// 本次下单需要冻结的保证金金额。
        margin_amount: u64,
    },
    /// 已有同方向仓位，本次加仓，需要新增保证金冻结。
    IncreasePosition {
        /// 保证金资产 ID。
        margin_asset_id: String,
        /// 保证金余额实体 ID。
        margin_balance_entity_id: String,
        /// 本次下单需要冻结的保证金金额。
        margin_amount: u64,
    },
    /// 反方向订单减少仓位，不创建新的保证金冻结。
    ReducePosition,
    /// 反方向订单刚好完全平仓，不创建新的保证金冻结。
    ClosePosition,
}

/// Hyperliquid perp 下单创建的聚合结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceHyperliquidPerpOrderOutcome {
    /// 已创建的订单聚合根。
    pub order: HyperliquidPerpOrder,
}

/// Hyperliquid perp 订单行为错误。
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum HyperliquidPerpOrderBehaviorError {
    #[error(transparent)]
    InvalidCloid(#[from] common_entity::CloidError),
    #[error(transparent)]
    InvalidAccount(#[from] common_entity::PartyIdError),
    #[error("{0} exceeds 128 bytes")]
    IdTooLong(&'static str),
    /// 下单数量必须大于零。
    #[error("perp order quantity must be greater than zero")]
    InvalidQuantity,
    /// 下单价格必须大于零。
    #[error("perp order price must be greater than zero")]
    InvalidPrice,
    /// 保证金冻结金额必须大于零。
    #[error("perp order margin amount must be greater than zero")]
    InvalidMarginAmount,
}

/// 已接受并可由撮合层读取的 Hyperliquid perp 订单快照。
///
/// 该实体只表示订单执行状态，不保存余额冻结子实体；它不表达仓位、手续费、PnL 或资金费。
/// 构造器假设输入来自已校验命令或事件回放，不重复执行业务拒绝规则。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HyperliquidPerpOrder {
    /// 本系统生成的稳定订单 ID。
    pub order_id: u64,
    /// Hyperliquid 返回的 numeric `oid`；尚未确认时可以为空。//todo delete
    pub exchange_oid: Option<u64>,
    /// Hyperliquid perp asset 编号。
    pub asset: u32,
    /// 订单所属账户 ID。//todo delete
    pub account_id: common_entity::PartyId,
    /// 合约展示名，例如 `BTC-PERP`。
    pub symbol: InlineId,
    /// 买卖方向。
    pub side: OrderSide,
    /// 执行方式。
    pub execution: HyperliquidPerpOrderExecution,
    /// 限价订单有效方式。
    pub time_in_force: HyperliquidPerpOrderTimeInForce,
    /// 合约数量。
    pub sz: u64,

    // /// 冻结费
    // pub taker_max_fee: u64,
    /// 已成交数量。
    pub filled_sz: u64,
    /// 订单生命周期状态。
    pub status: HyperliquidPerpOrderStatus,
    /// 是否只减仓。
    pub reduce_only: bool,
    /// 是否是强平流程发出的风险订单。
    pub is_liquidation: bool,
    /// 若是强平订单，则记录来源 liquidation id。//todo delete
    pub liquidation_id: Option<InlineId>,
    /// Hyperliquid `cloid`，客户端自定义订单 ID。
    pub client_order_id: Option<common_entity::Cloid>,
    // /// 订单创建时间，单位为 Unix 纳秒。
    // pub created_at: u64,
    // /// 订单最后更新时间，单位为 Unix 纳秒。
    // pub updated_at: u64,
    /// 当前订单实体版本。
    pub version: u64,
}

impl HyperliquidPerpOrder {
    /// 从已经校验过的业务事实或回放事件构造 Hyperliquid perp 订单。
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        order_id: u64,
        exchange_oid: Option<u64>,
        asset: u32,
        account_id: common_entity::PartyId,
        symbol: InlineId,
        side: OrderSide,
        execution: HyperliquidPerpOrderExecution,
        time_in_force: HyperliquidPerpOrderTimeInForce,
        qty: u64,
        reduce_only: bool,
        client_order_id: Option<common_entity::Cloid>,
    ) -> Self {
        Self {
            order_id,
            exchange_oid,
            asset,
            account_id,
            symbol,
            side,
            execution,
            time_in_force,
            sz: qty,
            filled_sz: 0,
            status: HyperliquidPerpOrderStatus::Open,
            reduce_only,
            is_liquidation: false,
            liquidation_id: None,
            client_order_id,
            version: 1,
        }
    }

    /// 可 BDD 规格化的聚合根行为：按四态仓位意图创建 Hyperliquid perp 订单。
    ///
    /// 该方法只创建订单聚合；余额冻结与流水由加载权威余额的 use case 编排。
    pub fn place(
        input: PlaceHyperliquidPerpOrderInput,
    ) -> Result<PlaceHyperliquidPerpOrderOutcome, HyperliquidPerpOrderBehaviorError> {
        if input.qty == 0 {
            return Err(HyperliquidPerpOrderBehaviorError::InvalidQuantity);
        }
        if input.execution.order_price() == 0 {
            return Err(HyperliquidPerpOrderBehaviorError::InvalidPrice);
        }
        let reduce_only = match input.intent {
            PlaceHyperliquidPerpOrderIntent::ReducePosition
            | PlaceHyperliquidPerpOrderIntent::ClosePosition => true,
            PlaceHyperliquidPerpOrderIntent::OpenPosition { margin_amount, .. }
            | PlaceHyperliquidPerpOrderIntent::IncreasePosition { margin_amount, .. } => {
                if margin_amount == 0 {
                    return Err(HyperliquidPerpOrderBehaviorError::InvalidMarginAmount);
                }

                false
            }
        };

        let order = Self::new(
            input.order_id,
            None,
            input.asset,
            input.account_id.try_into()?,
            input
                .symbol
                .parse()
                .map_err(|_| HyperliquidPerpOrderBehaviorError::IdTooLong("symbol"))?,
            input.side,
            input.execution,
            input.time_in_force,
            input.qty,
            reduce_only,
            input
                .client_order_id
                .as_deref()
                .map(common_entity::Cloid::parse)
                .transpose()?,
        );
        let order = if let Some(liquidation_id) = input.liquidation_id {
            order.with_liquidation(
                liquidation_id
                    .parse()
                    .map_err(|_| HyperliquidPerpOrderBehaviorError::IdTooLong("liquidation_id"))?,
            )
        } else {
            order
        };

        Ok(PlaceHyperliquidPerpOrderOutcome { order })
    }

    /// 返回带强平来源标记的订单快照。
    pub fn with_liquidation(mut self, liquidation_id: InlineId) -> Self {
        self.is_liquidation = true;
        self.liquidation_id = Some(liquidation_id);
        self
    }

    /// 返回带指定执行状态的订单快照。
    pub fn with_execution_state(
        mut self,
        status: HyperliquidPerpOrderStatus,
        filled_qty: u64,
    ) -> Self {
        self.status = status;
        self.filled_sz = filled_qty;
        self
    }

    /// 返回订单是否属于指定账户。
    pub fn belongs_to_account(&self, account_id: &str) -> bool {
        self.account_id.as_str() == account_id
    }

    /// 返回订单剩余可成交数量；已成交数量大于订单数量时返回 `None`。
    pub fn remaining_qty(&self) -> Option<u64> {
        self.sz.checked_sub(self.filled_sz)
    }

    /// 初始保证金，派出计算不存
    pub fn order_im(&self, mark_price: u64, leverage: u64) -> u64 {
        self.sz * mark_price / leverage
    }

    pub fn notional(&self, mark_price: u64) -> u64 {
        self.sz * mark_price
    }

    // 维持保证金 MM
    // 当前权益

    // mm_required  = tiered_mm(notional)                 // 维持保证金（按档位）
    // equity       = margin_backing(position) + uPnL     // 支撑这个仓位的权益

    /// 返回订单当前是否可进入撮合。
    pub fn is_matchable(&self) -> bool {
        matches!(
            self.status,
            HyperliquidPerpOrderStatus::Open | HyperliquidPerpOrderStatus::PartiallyFilled
        ) && self.remaining_qty().is_some_and(|qty| qty > 0)
    }

    /// 返回生命周期状态和成交数量是否一致。
    pub fn has_consistent_execution_state(&self) -> bool {
        match self.status {
            HyperliquidPerpOrderStatus::Open => self.filled_sz == 0,
            HyperliquidPerpOrderStatus::PartiallyFilled => {
                0 < self.filled_sz && self.filled_sz < self.sz
            }
            HyperliquidPerpOrderStatus::Filled => self.filled_sz == self.sz,
            HyperliquidPerpOrderStatus::Canceled => self.filled_sz <= self.sz,
            HyperliquidPerpOrderStatus::Rejected => self.filled_sz == 0,
        }
    }

    /// 返回订单是否交易指定 Hyperliquid asset。
    pub fn trades_asset(&self, asset: u32) -> bool {
        self.asset == asset
    }

    /// 返回订单是否交易指定展示合约。
    pub fn trades_symbol(&self, symbol: &str) -> bool {
        self.symbol.as_str() == symbol
    }

    /// 返回撮合时可比较的订单价格。
    pub fn order_price(&self) -> u64 {
        self.execution.order_price()
    }

    /// 返回订单限价价格。
    pub fn limit_price(&self) -> Option<u64> {
        self.execution.limit_price()
    }
}

impl HyperliquidPerpOrder {
    pub const FIELD_COUNT: u16 = 17;
    fn write_fields(
        &self,
        before: Option<&Self>,
        event: &mut common_entity::ReplayableDomainEventV7<&common_entity::Bump>,
    ) -> Result<(), common_entity::ReplayErrorV7> {
        if before.is_none_or(|old| old.order_id != self.order_id) {
            event.add_u64(1, before.map(|old| old.order_id), Some(self.order_id))?;
        }
        if before.is_none_or(|old| old.exchange_oid != self.exchange_oid) {
            event.add_u64(
                2,
                before.and_then(|old| old.exchange_oid),
                self.exchange_oid,
            )?;
        }
        if before.is_none_or(|old| old.asset != self.asset) {
            event.add_u32(3, before.map(|old| old.asset), Some(self.asset))?;
        }
        if before.is_none_or(|old| old.account_id != self.account_id) {
            event.add_str(
                4,
                before.map(|old| old.account_id.as_str()),
                Some(self.account_id.as_str()),
            )?;
        }
        if before.is_none_or(|old| old.symbol != self.symbol) {
            event.add_str(
                5,
                before.map(|old| old.symbol.as_str()),
                Some(self.symbol.as_str()),
            )?;
        }
        if before.is_none_or(|old| old.side != self.side) {
            event.add_u32(6, before.map(|old| old.side as u32), Some(self.side as u32))?;
        }
        if before.is_none_or(|old| old.execution.as_str() != self.execution.as_str()) {
            event.add_str(
                7,
                before.map(|old| old.execution.as_str()),
                Some(self.execution.as_str()),
            )?;
        }
        if before.is_none_or(|old| old.execution.order_price() != self.execution.order_price()) {
            event.add_u64(
                8,
                before.map(|old| old.execution.order_price()),
                Some(self.execution.order_price()),
            )?;
        }
        if before.is_none_or(|old| old.time_in_force != self.time_in_force) {
            event.add_u32(
                9,
                before.map(|old| old.time_in_force as u32),
                Some(self.time_in_force as u32),
            )?;
        }
        if before.is_none_or(|old| old.sz != self.sz) {
            event.add_u64(10, before.map(|old| old.sz), Some(self.sz))?;
        }
        if before.is_none_or(|old| old.filled_sz != self.filled_sz) {
            event.add_u64(11, before.map(|old| old.filled_sz), Some(self.filled_sz))?;
        }
        if before.is_none_or(|old| old.status != self.status) {
            event.add_u32(
                12,
                before.map(|old| old.status as u32),
                Some(self.status as u32),
            )?;
        }
        if before.is_none_or(|old| old.reduce_only != self.reduce_only) {
            event.add_bool(
                13,
                before.map(|old| old.reduce_only),
                Some(self.reduce_only),
            )?;
        }
        if before.is_none_or(|old| old.is_liquidation != self.is_liquidation) {
            event.add_bool(
                14,
                before.map(|old| old.is_liquidation),
                Some(self.is_liquidation),
            )?;
        }
        if before.is_none_or(|old| old.liquidation_id != self.liquidation_id) {
            event.add_str(
                15,
                before.and_then(|old| old.liquidation_id.as_ref().map(|value| value.as_str())),
                self.liquidation_id.as_ref().map(|value| value.as_str()),
            )?;
        }
        if before.is_none_or(|old| old.client_order_id != self.client_order_id) {
            event.add_bytes(
                16,
                before.and_then(|old| {
                    old.client_order_id
                        .as_ref()
                        .map(|value| value.as_bytes().as_slice())
                }),
                self.client_order_id
                    .as_ref()
                    .map(|value| value.as_bytes().as_slice()),
            )?;
        }
        if before.is_none_or(|old| old.version != self.version) {
            event.add_u64(17, before.map(|old| old.version), Some(self.version))?;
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

impl HyperliquidPerpOrder {
    pub fn partition(&self) -> u8 {
        todo!()
    }
}

impl Entity for HyperliquidPerpOrder {
    fn entity_id(&self) -> u64 {
        self.order_id
    }

    fn entity_type() -> u8 {
        HYPERLIQUID_PERP_ORDER_ENTITY_TYPE
    }

    fn four_color_archetype() -> FourColorArchetype
    where
        Self: Sized,
    {
        FourColorArchetype::MomentInterval
    }

    fn aggregate_role() -> AggregateRole
    where
        Self: Sized,
    {
        AggregateRole::AggregateRoot
    }

    fn financial_classification() -> FinancialClassification
    where
        Self: Sized,
    {
        FinancialClassification::BusinessVoucher
    }

    fn lsn(&self) -> u64 {
        self.version
    }

    fn is_derived() -> bool {
        false
    }

    fn owner_id(&self) -> common_entity::PartyId {
        self.account_id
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

impl LobOrder for HyperliquidPerpOrder {
    type Side = ();

    fn entity_type() -> u8 {
        todo!()
    }

    fn entity_id(&self) -> u64 {
        todo!()
    }

    fn symbol(&self) -> crate::account::symbol::Symbol {
        todo!()
    }

    fn side(&self) -> Self::Side {
        todo!()
    }

    fn is_buy_side(_side: Self::Side) -> bool {
        todo!()
    }

    fn px(&self) -> Decimal {
        todo!()
    }

    fn orig_size(&self) -> Decimal {
        todo!()
    }

    fn size(&self) -> Decimal {
        todo!()
    }

    fn created_at(&self) -> u64 {
        todo!()
    }

    fn entity_ver(&self) -> u64 {
        todo!()
    }

    fn is_active(&self) -> bool {
        todo!()
    }

    fn from_replay_event(
        _event: &common_entity::ReplayableDomainEventViewV7,
        _id: u64,
    ) -> Result<Self, LobError> {
        todo!()
    }

    fn apply_replay_event(
        self,
        _event: &common_entity::ReplayableDomainEventViewV7,
    ) -> Result<Self, LobError> {
        todo!()
    }
}
