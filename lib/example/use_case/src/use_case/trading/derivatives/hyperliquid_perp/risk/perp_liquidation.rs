use std::collections::BTreeMap;

use common_entity::{LogEntry, ReplayableDomainEventV7};
use example_core_entity::clearinghouse::perp_clearinghouse_state_v3::PerpClearinghouseStateV3;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{
    PlaceHyperliquidPerpOrderChanges, PlaceHyperliquidPerpOrderCmd, PlaceHyperliquidPerpOrderError,
    PlaceHyperliquidPerpOrderExecution,
};

/// 创建委托所需的完整事实；价格和数量按 Decimal 精确解析，不舍入。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiquidationCmd {
    pub liquidation_id: String,
    pub mark_prices: std::collections::BTreeMap<String, rust_decimal::Decimal>,
    pub maintenance_margin_rate: rust_decimal::Decimal,
}

/// 有多种结果，1，不需要强平， 2，强平
/// 强平又分 1，下强平单，其它动作

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaceOnlySpotOrderV3AfterChanges<'a> {
    NoAction,
    Backstop {
        liquidation_id: String,
    },
    Adl {
        liquidation_id: String,
    },
    Orders {
        liquidation_id: String,
        orders: Vec<PlaceHyperliquidPerpOrderChanges<'a>>,
    },
}

impl<'a> common_entity::ReplayableEntityChanged for PlaceOnlySpotOrderV3AfterChanges<'a> {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEventV7<&common_entity::Bump>> {
        match self {
            Self::Orders { orders, .. } => orders
                .iter()
                .flat_map(common_entity::ReplayableEntityChanged::replayable_events)
                .collect(),
            Self::NoAction | Self::Adl { .. } | Self::Backstop { .. } => Vec::new(),
        }
    }
}

/// 现货改单所需的 authoritative 状态快照。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiquidationState {
    pub clearinghouse_state: PerpClearinghouseStateV3,
    /// 每个活动仓位对应的普通 perp 下单 authoritative state。
    pub order_states: BTreeMap<String, crate::PlaceHyperliquidPerpOrderState>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PerpLiquidation;

impl common_entity::UseCaseV3Kernel for PerpLiquidation {
    type Command = LiquidationCmd;
    type StateGiven = LiquidationState;
    type Error = LiquidationError;
    type StateChanged<'a> = PlaceOnlySpotOrderV3AfterChanges<'a>;

    fn compute_state_changed_only_into_unchecked<'a>(
        &self,
        arena: &'a common_entity::Bump,
        cmd: &LogEntry<Self::Command>,
        given_state: &Self::StateGiven,
        state_changed: &mut Self::StateChanged<'a>,
    ) -> Result<(), Self::Error> {
        let changed = (|| -> Result<Self::StateChanged<'a>, Self::Error> {
            let clearinghouse_state = &given_state.clearinghouse_state;
            if cmd.liquidation_id.is_empty()
                || cmd.maintenance_margin_rate.is_sign_negative()
                || cmd.mark_prices.values().any(|p| !p.is_sign_positive())
            {
                return Err(LiquidationError::InvalidCommand);
            }
            if cmd.logical_ts() < clearinghouse_state.snapshot_at() {
                return Err(LiquidationError::StaleSnapshot);
            }
            let equity = clearinghouse_state.equity();
            let mm = clearinghouse_state.maintenance_margin_required();
            if equity <= rust_decimal::Decimal::ZERO {
                return Ok(PlaceOnlySpotOrderV3AfterChanges::Adl {
                    liquidation_id: cmd.liquidation_id.clone(),
                });
            }
            if equity * rust_decimal::Decimal::from(3) < mm * rust_decimal::Decimal::from(2) {
                return Ok(PlaceOnlySpotOrderV3AfterChanges::Backstop {
                    liquidation_id: cmd.liquidation_id.clone(),
                });
            }
            if equity <= mm {
                let mut orders = Vec::new();
                for (symbol, state) in &given_state.order_states {
                    let position = &state.position;
                    let mark = cmd
                        .mark_prices
                        .get(symbol)
                        .ok_or(LiquidationError::MissingMarkPrice)?;
                    let aggressive_price = *mark;
                    let size = position.signed_size().abs();
                    if size.is_zero() {
                        continue;
                    }
                    let child = PlaceHyperliquidPerpOrderCmd {
                        party_id: position.party_id().clone(),
                        symbol: state.market_symbol,
                        side: if position.is_short() {
                            crate::entity::OrderSide::Buy
                        } else {
                            crate::entity::OrderSide::Sell
                        },
                        size,
                        reduce_only: true,
                        execution: PlaceHyperliquidPerpOrderExecution::Market { aggressive_price },
                        cloid: None,
                        liquidation_id: Some(cmd.liquidation_id.clone()),
                    };
                    let child_log = common_entity::LogEntrySequencer::derive(cmd, child);
                    let changes = super::super::execution::place_perp_order::compute_place_hyperliquid_perp_order_changes(arena,
                        &child_log,
                        state,
                    )
                    .map_err(|source| LiquidationError::Order {
                        symbol: symbol.clone(),
                        source,
                    })?;
                    orders.push(changes);
                }
                return Ok(PlaceOnlySpotOrderV3AfterChanges::Orders {
                    liquidation_id: cmd.liquidation_id.clone(),
                    orders,
                });
            }
            Ok(PlaceOnlySpotOrderV3AfterChanges::NoAction)
        })()?;
        *state_changed = changed;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum LiquidationError {
    #[error("invalid liquidation command")]
    InvalidCommand,
    #[error("liquidation snapshot is stale")]
    StaleSnapshot,
    #[error("mark price is missing")]
    MissingMarkPrice,
    #[error("mark price cannot be represented as an order price")]
    InvalidMarkPrice,
    #[error("liquidation order for {symbol} failed: {source}")]
    Order {
        symbol: String,
        source: PlaceHyperliquidPerpOrderError,
    },
}

#[cfg(all(test, feature = "allocation-contract"))]
mod allocation_contract_tests {
    use std::collections::BTreeMap;
    use std::hint::black_box;

    use common_entity::fsm_v3::FsmKernel;
    use common_entity::harness::alloc_guard;
    use common_entity::{LogEntrySequencer, UseCaseV3Kernel};
    use example_core_entity::account::coin::Coin;
    use example_core_entity::clearinghouse::perp_clearinghouse_state_v3::{
        CrossPositionInput, PerpClearinghouseStateV3,
    };
    use example_core_entity::entity::perp::trade::position_v4::{
        FillSource, Leverage, MarginMode, PositionEvent, PositionFill, PositionV4,
    };
    use example_core_entity::{BalanceV2, PartyId};
    use rust_decimal::Decimal;

    use super::*;

    #[test]
    fn healthy_account_liquidation_returns_no_action_without_allocating() {
        let arena = &common_entity::Bump::new();
        let owner = PartyId::new("alice").expect("valid static party id");
        let balance = BalanceV2::new(
            owner.clone(),
            7,
            u64::from(Coin::USDC.index()),
            100_000,
            0,
            10,
            1,
        );
        let empty_position = PositionV4::new(
            1,
            7,
            Coin::BTC,
            Leverage {
                leverage_type: MarginMode::Cross,
                value: 5,
                raw_usd: None,
            },
            1,
        )
        .expect("position fixture");
        let fill = LogEntrySequencer::from_metadata_with_topic_at(
            1,
            1,
            0,
            0,
            2,
            0,
            owner,
            PositionEvent::TradeFilled {
                fill: PositionFill {
                    signed_quantity: Decimal::ONE,
                    price: Decimal::from(100),
                    source: FillSource::Regular,
                },
                logical_ts: 0,
                lsn: 0,
            },
        );
        let mut position = empty_position.clone();
        empty_position
            .derive_transition_into_unchecked(
                fill.metadata(),
                fill.payload().clone(),
                &mut position,
            )
            .expect("open position fixture");
        let state = LiquidationState {
            clearinghouse_state: PerpClearinghouseStateV3::build(
                balance,
                vec![CrossPositionInput {
                    position,
                    mark_price: Decimal::from(100),
                    maintenance_margin_rate: Decimal::new(5, 2),
                }],
                100,
            )
            .expect("clearinghouse fixture"),
            order_states: BTreeMap::new(),
        };
        let command = LogEntrySequencer::from_metadata_with_topic_at(
            1,
            2,
            100,
            0,
            200,
            0,
            owner,
            LiquidationCmd {
                liquidation_id: "liq-1".to_owned(),
                mark_prices: BTreeMap::from([("BTC".to_owned(), Decimal::from(100))]),
                maintenance_margin_rate: Decimal::new(5, 2),
            },
        );
        let mut changed = PlaceOnlySpotOrderV3AfterChanges::NoAction;

        alloc_guard::reset();
        alloc_guard::enable();
        let result = PerpLiquidation.compute_state_changed_only_into_unchecked(
            arena,
            black_box(&command),
            black_box(&state),
            black_box(&mut changed),
        );
        let (allocations, bytes) = alloc_guard::snapshot();
        alloc_guard::disable();

        assert_eq!(
            allocations, 0,
            "PerpLiquidation: {allocations} 次分配，新增 {bytes} 字节"
        );
        assert_eq!(
            bytes, 0,
            "PerpLiquidation: {allocations} 次分配，新增 {bytes} 字节"
        );
        result.expect("健康账户不应生成强平错误");
        assert!(matches!(
            changed,
            PlaceOnlySpotOrderV3AfterChanges::NoAction
        ));
    }
}
