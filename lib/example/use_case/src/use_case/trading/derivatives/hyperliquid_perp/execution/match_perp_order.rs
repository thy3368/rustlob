use common_entity::{
    CreatedEntityEvent, EntityError, EntityEventV7, LogEntry, LogEntrySequencer,
    ReplayableDomainEventV7, UpdatedEntityEvents,
};
use rust_decimal::Decimal;
use thiserror::Error;

use crate::entity::{
    MatchPerpOrderV3Input, PartyId, PerpOrderV3, PerpOrderV3Error, PerpTradeV3, SpotOrderStatus,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchHyperliquidPerpOrderCmd {
    pub operator: PartyId,
    pub taker_order_id: u64,
    pub match_id: u64,
    pub executed_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchHyperliquidPerpOrderState {
    pub taker_order: PerpOrderV3,
    pub maker_orders: Vec<PerpOrderV3>,
    pub taker_fee_rate: Decimal,
    pub maker_fee_rate: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MatchHyperliquidPerpOrderError {
    #[error(transparent)]
    Replay(#[from] EntityError),
    #[error("taker order id and match id must be non-zero")]
    InvalidCommand,
    #[error("taker order does not match command")]
    TakerOrderMismatch,
    #[error("order is not matchable")]
    OrderNotMatchable,
    #[error("maker order is incompatible with taker")]
    IncompatibleMaker,
    #[error("no trades were matched")]
    NoTradesMatched,
    #[error("arithmetic overflow while matching")]
    ArithmeticOverflow,
    #[error(transparent)]
    Order(#[from] PerpOrderV3Error),
    #[error("order FSM did not return a match outcome")]
    MissingOutcome,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct MatchHyperliquidPerpOrderUseCase;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchHyperliquidPerpOrderChanges<'a> {
    pub created_trades: Vec<CreatedEntityEvent<'a, PerpTradeV3>>,
    pub updated_maker_orders: Vec<UpdatedEntityEvents<'a, PerpOrderV3>>,
    pub updated_taker_order: UpdatedEntityEvents<'a, PerpOrderV3>,
}

impl<'a> MatchHyperliquidPerpOrderChanges<'a> {
    pub fn preallocated(
        arena: &'a common_entity::Bump,
        state: &MatchHyperliquidPerpOrderState,
    ) -> Self {
        Self {
            created_trades: Vec::with_capacity(state.maker_orders.len()),
            updated_maker_orders: Vec::with_capacity(state.maker_orders.len()),
            updated_taker_order: UpdatedEntityEvents::from_event_slots(
                state.taker_order,
                [common_entity::ReplayableDomainEventV7::slot(
                    arena,
                    PerpOrderV3::FIELD_COUNT,
                )],
            ),
        }
    }
}

impl<'a> common_entity::ReplayableEntityChanged for MatchHyperliquidPerpOrderChanges<'a> {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEventV7<&common_entity::Bump>> {
        let mut events =
            Vec::with_capacity(self.created_trades.len() + self.updated_maker_orders.len() + 1);
        for (trade, maker) in self.created_trades.iter().zip(&self.updated_maker_orders) {
            events.push(trade.event());
            events.extend(maker.events());
        }
        events.extend(self.updated_taker_order.events());
        events
    }
}

impl common_entity::UseCaseV3Kernel for MatchHyperliquidPerpOrderUseCase {
    type Command = MatchHyperliquidPerpOrderCmd;
    type StateGiven = MatchHyperliquidPerpOrderState;
    type Error = MatchHyperliquidPerpOrderError;
    type StateChanged<'a> = MatchHyperliquidPerpOrderChanges<'a>;

    fn check_command_unchecked(&self, cmd: &LogEntry<Self::Command>) -> Result<(), Self::Error> {
        if cmd.taker_order_id == 0 || cmd.match_id == 0 {
            return Err(MatchHyperliquidPerpOrderError::InvalidCommand);
        }
        Ok(())
    }

    fn validate_state_given_unchecked(
        &self,
        cmd: &LogEntry<Self::Command>,
        state: &Self::StateGiven,
    ) -> Result<(), Self::Error> {
        if state.taker_order.comon_order.order_id != cmd.taker_order_id {
            return Err(MatchHyperliquidPerpOrderError::TakerOrderMismatch);
        }
        validate_matchable(&state.taker_order)?;
        if state.taker_fee_rate < Decimal::ZERO || state.maker_fee_rate < Decimal::ZERO {
            return Err(MatchHyperliquidPerpOrderError::InvalidCommand);
        }
        Ok(())
    }

    fn compute_state_changed_into_unchecked<'a>(
        &self,
        arena: &'a common_entity::Bump,
        cmd: &LogEntry<Self::Command>,
        state: &Self::StateGiven,
        out: &mut Self::StateChanged<'a>,
    ) -> Result<(), Self::Error> {
        let created_trades = &mut out.created_trades;
        created_trades.clear();
        let updated_maker_orders = &mut out.updated_maker_orders;
        updated_maker_orders.clear();
        out.updated_taker_order.reset_from(&state.taker_order);
        let taker_before = state.taker_order;
        let input = MatchPerpOrderV3Input {
            match_id: cmd.match_id,
            maker_fee_rate: state.maker_fee_rate,
            taker_fee_rate: state.taker_fee_rate,
            timestamp: cmd.executed_at,
        };
        let makers = arena.alloc_slice_copy(&state.maker_orders);
        let mut projection = Ok(());
        created_trades.reserve(makers.len());
        updated_maker_orders.reserve(makers.len());
        let taker_after =
            taker_before.match_orders_into(makers, input, cmd.metadata(), |trade| {
                if projection.is_err() {
                    return;
                }
                projection = (|| -> Result<(), MatchHyperliquidPerpOrderError> {
                    let index = u32::try_from(created_trades.len())
                        .ok()
                        .and_then(|i| i.checked_mul(2))
                        .ok_or(MatchHyperliquidPerpOrderError::ArithmeticOverflow)?;
                    let metadata = LogEntrySequencer::derive_at(cmd, index, ());
                    let event = trade.create_event(arena, metadata.metadata())?;
                    created_trades.push(CreatedEntityEvent::new(trade, event));
                    Ok(())
                })();
            })?;
        projection?;
        for (pair_index, (maker_before, maker_after)) in state
            .maker_orders
            .iter()
            .zip(makers.iter().copied())
            .filter(|(before, after)| *before != after)
            .enumerate()
        {
            let pair_index = u32::try_from(pair_index)
                .map_err(|_| MatchHyperliquidPerpOrderError::ArithmeticOverflow)?;
            let trade_index = pair_index
                .checked_mul(2)
                .ok_or(MatchHyperliquidPerpOrderError::ArithmeticOverflow)?;
            let maker_index = trade_index
                .checked_add(1)
                .ok_or(MatchHyperliquidPerpOrderError::ArithmeticOverflow)?;
            let maker_metadata = LogEntrySequencer::derive_at(cmd, maker_index, ());
            let maker_event =
                maker_after.update_event(arena, maker_before, maker_metadata.metadata())?;
            updated_maker_orders.push(UpdatedEntityEvents::new(maker_after, [maker_event]));
        }
        if created_trades.len() != updated_maker_orders.len() {
            return Err(MatchHyperliquidPerpOrderError::MissingOutcome);
        }
        let taker_index = u32::try_from(created_trades.len())
            .ok()
            .and_then(|i| i.checked_mul(2))
            .ok_or(MatchHyperliquidPerpOrderError::ArithmeticOverflow)?;
        let metadata = LogEntrySequencer::derive_at(cmd, taker_index, ());
        *out.updated_taker_order.after_mut() = taker_after;
        out.updated_taker_order
            .project_update_from(
                &taker_before,
                metadata.metadata(),
                |after, before, meta, event| {
                    after.write_update(before, meta, event)?;
                    event.domain_event_type = PerpOrderV3::MATCH_EVENT_TYPE;
                    Ok(())
                },
            )
            .map_err(PerpOrderV3Error::from)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use common_entity::{Entity, LogEntrySequencer, ReplayableEntityChanged, UseCaseV3};

    use super::*;
    use crate::entity::account::coin::Coin;
    use crate::entity::account::symbol::Symbol;
    use crate::entity::common::{OrderBase, OrderTrigger, PriceType};
    use crate::entity::{OrderGroupRelation, OrderSide, OrderTif};

    fn order(
        owner: &str,
        order_id: u64,
        side: OrderSide,
        price: Decimal,
        size: Decimal,
        status: SpotOrderStatus,
    ) -> PerpOrderV3 {
        PerpOrderV3 {
            comon_order: OrderBase {
                owner: PartyId::new(owner).unwrap(),
                order_id,
                symbol: Symbol::new(1, Coin::BTC, Coin::USDT),
                side,
                limit_px: price,
                size,
                orig_size: size,
                execution: PriceType::Limit,
                tif: OrderTif::Gtc,
                trigger: OrderTrigger::None,
                trigger_px: None,
                group_relation: OrderGroupRelation::Standalone,
                status,
                created_at: 10,
                updated_at: 10,
                ..OrderBase::default()
            },
            reduce_only: false,
            is_liquidation: false,
        }
    }

    #[test]
    fn multiple_makers_keep_trade_ownership_and_replay_in_match_order() {
        let arena = &common_entity::Bump::new();
        // Rule: 每个成交唯一持有其创建事件，回放按 trade/maker 配对，最后更新 taker。
        // Given: 一个买方 taker 依次吃掉两个卖方 maker。
        let command = LogEntrySequencer::from_metadata_with_topic_at(
            7,
            3,
            42,
            99,
            20,
            5,
            PartyId::new("operator").unwrap(),
            MatchHyperliquidPerpOrderCmd {
                operator: PartyId::new("operator").unwrap(),
                taker_order_id: 100,
                match_id: 9,
                executed_at: 20,
            },
        );
        let state = MatchHyperliquidPerpOrderState {
            taker_order: order(
                "taker",
                100,
                OrderSide::Buy,
                Decimal::new(101, 0),
                Decimal::new(3, 0),
                SpotOrderStatus::Open,
            ),
            maker_orders: vec![
                order(
                    "maker-a",
                    201,
                    OrderSide::Sell,
                    Decimal::new(100, 0),
                    Decimal::new(1, 0),
                    SpotOrderStatus::Open,
                ),
                order(
                    "maker-b",
                    202,
                    OrderSide::Sell,
                    Decimal::new(101, 0),
                    Decimal::new(2, 0),
                    SpotOrderStatus::Open,
                ),
            ],
            taker_fee_rate: Decimal::new(1, 3),
            maker_fee_rate: Decimal::new(5, 4),
        };
        // When: 撮合 use case 计算本次唯一 after truth。
        let mut changes = MatchHyperliquidPerpOrderChanges::preallocated(arena, &state);
        MatchHyperliquidPerpOrderUseCase
            .compute_state_changed_into(arena, &command, &state, &mut changes)
            .unwrap();

        // Then: trade after truth 与 create event 同属一个容器，maker/taker 业务结果不变。
        assert_eq!(changes.created_trades.len(), 2);
        assert_eq!(changes.updated_maker_orders.len(), 2);
        assert_eq!(
            changes
                .created_trades
                .iter()
                .map(|created| created.after().trade_base.maker_order_id)
                .collect::<Vec<_>>(),
            vec![201, 202]
        );
        for created in &changes.created_trades {
            assert_eq!(created.event().entity_id, created.after().entity_id());
            assert_eq!(created.event().entity_type, PerpTradeV3::entity_type());
        }
        assert!(
            changes
                .updated_maker_orders
                .iter()
                .all(|maker| maker.after().comon_order.status == SpotOrderStatus::Filled)
        );
        assert_eq!(
            changes.updated_taker_order.after().comon_order.status,
            SpotOrderStatus::Filled
        );
        assert_eq!(
            changes.updated_taker_order.after().comon_order.size,
            Decimal::ZERO
        );

        let events = changes.replayable_events();
        assert_eq!(events.len(), 5);
        assert_eq!(
            events
                .iter()
                .map(|event| event.entity_id)
                .collect::<Vec<_>>(),
            vec![9_000_001, 201, 9_000_002, 202, 100]
        );
        assert_eq!(
            events
                .iter()
                .map(|event| event.command_index)
                .collect::<Vec<_>>(),
            vec![0, 1, 2, 3, 4]
        );
        assert!(events.iter().all(|event| {
            event.lsn == 42 && event.logical_ts == 20 && event.t == 7 && event.p == 3
        }));
    }
}

fn validate_matchable(order: &PerpOrderV3) -> Result<(), MatchHyperliquidPerpOrderError> {
    if order.comon_order.size <= Decimal::ZERO
        || order.comon_order.limit_px <= Decimal::ZERO
        || !matches!(
            order.comon_order.status,
            SpotOrderStatus::Pending | SpotOrderStatus::Open | SpotOrderStatus::PartiallyFilled
        )
    {
        return Err(MatchHyperliquidPerpOrderError::OrderNotMatchable);
    }
    Ok(())
}
