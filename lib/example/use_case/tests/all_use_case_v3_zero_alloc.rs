//! 默认运行行为断言，allocation-contract 额外检查计算窗口的堆活动。

use std::collections::BTreeMap;
use std::hint::black_box;

use ::common_entity::harness::alloc_guard::Guard;
use ::common_entity::{
    EntityEventV7, LogEntry, LogEntrySequencer, ReplayableDomainEventV7, UpdatedEntityEvents,
    UseCaseV3, UseCaseV3Kernel,
};
use example_core_entity::account::coin::Coin;
use example_core_entity::account::symbol::Symbol;
use example_core_entity::common::FundingRate;
use example_core_entity::entity::common::common_order::{OrderBase, OrderTrigger, PriceType};
use example_core_entity::entity::common::common_trade::TradeBase;
use example_core_entity::entity::common::order_primitives::{
    OrderGroupRelation, OrderSide, OrderTif, OrderType,
};
use example_core_entity::entity::perp::trade::perp_position_v3::FundingAccumulatorV3;
use example_core_entity::spot::{SpotTradeSettlementStatus, SpotTradeV3};
use example_core_entity::{
    BalanceV2, MarginModeV3, PartyId, PerpOrderV3, PerpPositionV3, PerpTradeKind, PerpTradeV3,
    PerpTradeV3State, ScheduledCancel, SpotOrderStatus, SpotOrderV7,
};
use example_core_use_case::*;
use rust_decimal::Decimal;

#[global_allocator]
static GLOBAL: Guard = Guard;

#[test]
fn allocation_guard_is_installed() {
    ::common_entity::harness::alloc_guard::AllocationProbe::assert_installed();
}

// settlement 是私有模块，直接编译同一份内核源码。
#[path = "../src/use_case/settlement/spot/unfreeze_4_order.rs"]
mod unfreeze;

#[track_caller]
fn measure<'a, K: UseCaseV3Kernel>(
    arena: &'a ::common_entity::Bump,
    kernel: K,
    cmd: &LogEntry<K::Command>,
    state: &K::StateGiven,
    changed: &mut K::StateChanged<'a>,
    indices: &[u32],
    verify: impl Fn(&K::StateChanged<'a>),
) where
    K::Error: std::fmt::Debug,
    K::StateGiven: Clone + PartialEq + std::fmt::Debug,
{
    let before = state.clone();
    kernel.check_command(cmd).unwrap();
    kernel.validate_state_given(cmd, state).unwrap();
    #[cfg(not(feature = "allocation-contract"))]
    let result = kernel.compute_state_changed_only_into(
        arena,
        black_box(cmd),
        black_box(state),
        black_box(&mut *changed),
    );
    #[cfg(feature = "allocation-contract")]
    let result = ::common_entity::assert_zero_heap_activity!({
        kernel.compute_state_changed_only_into(
            arena,
            black_box(cmd),
            black_box(state),
            black_box(changed),
        )
    });
    result.unwrap();
    assert_eq!(&before, state);
    let replay = ::common_entity::ReplayableEntityChanged::replayable_events(changed);
    assert_eq!(replay.len(), indices.len());
    for (event, &index) in replay.iter().zip(indices) {
        assert_eq!(
            (event.lsn, event.logical_ts, event.command_index),
            (cmd.lsn(), cmd.logical_ts(), index)
        );
    }
    verify(changed);
    #[cfg(not(feature = "allocation-contract"))]
    {
        use ::common_entity::ReplayableEntityChanged;
        let snapshot = |output: &K::StateChanged<'a>| {
            output
                .replayable_events()
                .iter()
                .map(|e| {
                    (
                        e.entity_type,
                        e.entity_id,
                        e.domain_event_type,
                        e.lsn,
                        e.logical_ts,
                        e.command_index,
                    )
                })
                .collect::<Vec<_>>()
        };
        let events = snapshot(changed);
        assert!(!events.is_empty());
        kernel
            .compute_state_changed_into(arena, cmd, state, changed)
            .unwrap();
        assert_eq!(events, snapshot(changed));
        assert_eq!(&before, state);
        verify(changed);
    }
}

fn slot(
    arena: &::common_entity::Bump,
    capacity: u16,
) -> ReplayableDomainEventV7<&::common_entity::Bump> {
    ReplayableDomainEventV7::slot(arena, capacity)
}

fn updated<'a, T: ::common_entity::fsm_v3::FsmKernel + Clone>(
    arena: &'a ::common_entity::Bump,
    before: &T,
) -> UpdatedEntityEvents<'a, T> {
    UpdatedEntityEvents::from_event_slots(
        before.clone(),
        [slot(arena, T::MAX_FIELD_CHANGES as u16)],
    )
}

fn party(name: &str) -> PartyId {
    PartyId::new(name).unwrap()
}

fn check_balance(b: &BalanceV2, available: i64, frozen: i64) {
    assert_eq!(b.available(), Decimal::from(available));
    assert_eq!(b.frozen(), Decimal::from(frozen));
}

fn check_event(events: &[ReplayableDomainEventV7<&::common_entity::Bump>]) {
    let [event] = events else {
        panic!("应恰好产生一个事件")
    };
    assert_eq!(event.lsn, 100);
    assert!(!event.metadata().is_empty());
}

fn log<T>(payload: T) -> LogEntry<T> {
    LogEntrySequencer::from_metadata_with_topic_at(1, 2, 100, 0, 200, 0, party("alice"), payload)
}

fn balance(owner: PartyId, account_id: u64, coin: Coin, available: i64, frozen: i64) -> BalanceV2 {
    BalanceV2::new(
        owner,
        account_id,
        u64::from(coin.index()),
        available,
        frozen,
        10,
        1,
    )
}

fn position(id: u64, owner: PartyId, signed_size: Decimal) -> PerpPositionV3 {
    PerpPositionV3::new(
        id,
        owner,
        Coin::BTC,
        signed_size,
        if signed_size.is_zero() {
            Decimal::ZERO
        } else {
            Decimal::from(100)
        },
        Decimal::from(5),
        MarginModeV3::Cross,
        None,
        Decimal::ZERO,
        FundingAccumulatorV3::default(),
        Decimal::ZERO,
        1,
    )
    .expect("position fixture")
}

fn perp_order(owner: &str, id: u64, side: OrderSide, price: i64, size: i64) -> PerpOrderV3 {
    PerpOrderV3 {
        comon_order: OrderBase {
            owner: party(owner),
            order_id: id,
            symbol: Symbol::new(1, Coin::BTC, Coin::USDT),
            side,
            limit_px: Decimal::from(price),
            size: Decimal::from(size),
            orig_size: Decimal::from(size),
            execution: PriceType::Limit,
            tif: OrderTif::Gtc,
            trigger: OrderTrigger::None,
            trigger_px: None,
            group_relation: OrderGroupRelation::Standalone,
            status: SpotOrderStatus::Open,
            created_at: 10,
            updated_at: 10,
            lsn: 1,
            ..OrderBase::default()
        },
        reduce_only: false,
        is_liquidation: false,
    }
}

fn perp_trade(id: u64, taker: &str, maker: &str) -> PerpTradeV3 {
    PerpTradeV3 {
        trade_base: TradeBase {
            trade_id: id,
            symbol: Symbol::new(1, Coin::BTC, Coin::USDT),
            taker_party: party(taker),
            maker_party: party(maker),
            taker_order_id: id + 10,
            maker_order_id: id + 20,
            taker_side: OrderSide::Buy,
            price: Decimal::from(100),
            size: Decimal::ONE,
            taker_fee: Decimal::ZERO,
            maker_fee: Decimal::ZERO,
            created_at: 10,
            updated_at: 10,
            version: 1,
        },
        state: PerpTradeV3State::Unsettled,
        kind: PerpTradeKind::Normal,
        reference_id: None,
        taker_start_position: Decimal::ZERO,
        maker_start_position: Decimal::ZERO,
        taker_closed_pnl: Decimal::ZERO,
        maker_closed_pnl: Decimal::ZERO,
        liquidation: None,
    }
}

#[test]
fn deposit_quote_computes_a_credited_balance_without_allocating() {
    let arena = &::common_entity::Bump::with_capacity(131072);
    // Given 账户有 100 USDT。
    let cmd = log(DepositQuoteCmd {
        party_id: "alice".into(),
        amount: 10,
    });
    let state = DepositQuoteState {
        quote_balance: balance(party("alice"), 7, Coin::USDT, 100, 0),
    };
    let mut changed = DepositQuoteChanges::preallocated(arena, state.quote_balance.clone());
    // When 充值 10。
    measure(
        arena,
        DepositQuoteUseCase,
        &cmd,
        &state,
        &mut changed,
        &[0],
        |changed| {
            // Then 可用余额增加到 110。
            check_balance(changed.updated_quote_balance.after(), 110, 0);
            check_event(changed.updated_quote_balance.events());
        },
    );
    assert_stable(arena, DepositQuoteUseCase, &cmd, &state, &mut changed);
    let next = LogEntrySequencer::from_metadata_with_topic_at(
        1,
        2,
        101,
        0,
        300,
        0,
        party("alice"),
        DepositQuoteCmd {
            party_id: "alice".into(),
            amount: 7,
        },
    );
    let other = DepositQuoteState {
        quote_balance: balance(party("alice"), 7, Coin::USDT, 25, 0),
    };
    DepositQuoteUseCase
        .compute_state_changed_into(arena, &next, &other, &mut changed)
        .unwrap();
    check_balance(changed.updated_quote_balance.after(), 32, 0);
    let [event] = changed.updated_quote_balance.events() else {
        panic!("充值只产生一条事件")
    };
    assert_eq!((event.lsn, event.logical_ts), (101, 300));
}

#[test]
fn withdraw_quote_computes_a_debited_balance_without_allocating() {
    let arena = &::common_entity::Bump::with_capacity(131072);
    // Given 账户有 100 USDT。
    let cmd = log(WithdrawQuoteCmd {
        party_id: "alice".into(),
        amount: 10,
    });
    let state = WithdrawQuoteState {
        quote_balance: balance(party("alice"), 7, Coin::USDT, 100, 0),
    };
    let mut changed = WithdrawQuoteChanges::preallocated(arena, state.quote_balance.clone());
    // When 提现 10。
    measure(
        arena,
        WithdrawQuoteUseCase,
        &cmd,
        &state,
        &mut changed,
        &[0],
        |changed| {
            // Then 可用余额减少到 90。
            check_balance(changed.updated_quote_balance.after(), 90, 0);
            check_event(changed.updated_quote_balance.events());
        },
    );
    assert_stable(arena, WithdrawQuoteUseCase, &cmd, &state, &mut changed);
}

fn spot_order(
    owner: PartyId,
    id: u64,
    status: SpotOrderStatus,
    side: OrderSide,
    frozen: Decimal,
) -> SpotOrderV7 {
    SpotOrderV7::from_record(OrderBase {
        owner,
        order_id: id,
        symbol: Symbol::new(1, Coin::BTC, Coin::USDT),
        side,
        limit_px: Decimal::from(100),
        size: Decimal::ONE,
        orig_size: Decimal::ONE,
        execution: PriceType::Limit,
        tif: OrderTif::Gtc,
        status,
        buy_quote_principal_frozen: if side == OrderSide::Buy {
            frozen
        } else {
            Decimal::ZERO
        },
        sell_base_principal_frozen: if side == OrderSide::Sell {
            frozen
        } else {
            Decimal::ZERO
        },
        lsn: 1,
        ..OrderBase::default()
    })
    .expect("spot order fixture")
}

#[test]
fn freeze_spot_order_computes_a_frozen_balance_without_allocating() {
    let arena = &::common_entity::Bump::with_capacity(131072);
    // Given 买单需要 100 USDT。
    let owner = party("alice");
    let state = FreezeSpotOrderV2State {
        order: spot_order(
            owner,
            42,
            SpotOrderStatus::Pending,
            OrderSide::Buy,
            Decimal::ZERO,
        ),
        balance: balance(owner, 7, Coin::USDT, 150, 0),
    };
    let cmd = log(FreezeSpotOrderV2Cmd { order_id: 42 });
    let mut changed = FreezeSpotOrderV2AfterChanges {
        balance_after: state.balance.clone(),
        event: slot(arena, BalanceV2::FIELD_COUNT),
    };
    // When 冻结买单本金。
    measure(
        arena,
        Freeze4SpotOrderV2UseCase,
        &cmd,
        &state,
        &mut changed,
        &[0],
        |changed| {
            // Then 可用余额减少，冻结余额等额增加。
            check_balance(&changed.balance_after, 50, 100);
            check_event(std::slice::from_ref(&changed.event));
        },
    );
    assert_stable(arena, Freeze4SpotOrderV2UseCase, &cmd, &state, &mut changed);
}

#[test]
fn unfreeze_and_pay_spot_trade_updates_all_four_participant_balances_without_allocating() {
    let arena = &::common_entity::Bump::with_capacity(131072);
    // Given 双方已冻结 100 USDT 和 1 BTC。
    let buyer = party("buyer");
    let seller = party("seller");
    let trade = SpotTradeV3 {
        comon_trade: TradeBase {
            trade_id: 42,
            symbol: Symbol::new(1, Coin::BTC, Coin::USDT),
            taker_party: buyer,
            maker_party: seller,
            taker_order_id: 1,
            maker_order_id: 2,
            taker_side: OrderSide::Buy,
            price: Decimal::from(100),
            size: Decimal::ONE,
            taker_fee: Decimal::ZERO,
            maker_fee: Decimal::ZERO,
            created_at: 10,
            updated_at: 10,
            version: 1,
        },
        settlement_status: SpotTradeSettlementStatus::Unsettled,
        lsn: 1,
        command_index: 0,
    };
    let state = UnFreezeSpotOrderV2State {
        trade,
        buyer_base_balance: balance(buyer, 7, Coin::BTC, 0, 0),
        buyer_quote_balance: balance(buyer, 7, Coin::USDT, 0, 100),
        seller_base_balance: balance(seller, 8, Coin::BTC, 0, 1),
        seller_quote_balance: balance(seller, 8, Coin::USDT, 0, 0),
    };
    let cmd = log(UnFreezeSpotOrderV2Cmd { trade_id: 42 });
    let mut changed = UnFreezeSpotOrderV2AfterChanges::preallocated(arena, &state);
    // When 结算现货成交。
    measure(
        arena,
        UnFreeze4SpotOrderV2UseCase,
        &cmd,
        &state,
        &mut changed,
        &[0, 1, 2, 3, 4],
        |changed| {
            // Then 双方收款且冻结本金全部扣除。
            assert_eq!(
                changed.trade.after().settlement_status,
                SpotTradeSettlementStatus::Settled
            );
            check_event(changed.trade.events());
            for (change, owner, coin, amount) in [
                (&changed.buyer_base_balance, buyer, Coin::BTC, 1),
                (&changed.buyer_quote_balance, buyer, Coin::USDT, 0),
                (&changed.seller_base_balance, seller, Coin::BTC, 0),
                (&changed.seller_quote_balance, seller, Coin::USDT, 100),
            ] {
                assert_eq!(change.after().party_id(), &owner);
                assert_eq!(change.after().coin_idx(), u64::from(coin.index()));
                check_balance(change.after(), amount, 0);
                check_event(change.events());
            }
        },
    );
    assert_stable(
        arena,
        UnFreeze4SpotOrderV2UseCase,
        &cmd,
        &state,
        &mut changed,
    );
}

#[test]
fn match_perp_order_with_a_nonempty_maker_set_reports_zero_allocations() {
    let arena = &::common_entity::Bump::with_capacity(131072);
    // Given 买价 101 与卖价 100 交叉。
    let cmd = log(MatchHyperliquidPerpOrderCmd {
        operator: party("operator"),
        taker_order_id: 100,
        match_id: 9,
        executed_at: 200,
    });
    let state = MatchHyperliquidPerpOrderState {
        taker_order: perp_order("taker", 100, OrderSide::Buy, 101, 1),
        maker_orders: vec![perp_order("maker", 201, OrderSide::Sell, 100, 1)],
        taker_fee_rate: Decimal::ZERO,
        maker_fee_rate: Decimal::ZERO,
    };
    let mut changed = MatchHyperliquidPerpOrderChanges::preallocated(arena, &state);
    // When 撮合两笔等量订单。
    measure(
        arena,
        MatchHyperliquidPerpOrderUseCase,
        &cmd,
        &state,
        &mut changed,
        &[0, 1, 2],
        |changed| {
            // Then 按挂单价成交，双方全部成交。
            let [trade] = changed.created_trades.as_slice() else {
                panic!("应有一笔成交")
            };
            let fill = &trade.after().trade_base;
            assert_eq!((fill.taker_order_id, fill.maker_order_id), (100, 201));
            assert_eq!((fill.price, fill.size), (Decimal::from(100), Decimal::ONE));
            assert_eq!(trade.event().lsn, cmd.lsn());
            for order in [
                &changed.updated_taker_order,
                &changed.updated_maker_orders[0],
            ] {
                assert_eq!(order.after().comon_order.status, SpotOrderStatus::Filled);
                check_event(order.events());
            }
        },
    );
}

#[test]
fn place_perp_order_computes_order_and_margin_without_allocating() {
    let arena = &::common_entity::Bump::with_capacity(131072);
    // Given 账户使用五倍杠杆。
    let owner = party("alice");
    let symbol = Symbol::new(1, Coin::BTC, Coin::USDT);
    let cmd = log(PlaceHyperliquidPerpOrderCmd {
        party_id: owner,
        symbol,
        side: OrderSide::Buy,
        size: Decimal::ONE,
        reduce_only: false,
        execution: PlaceHyperliquidPerpOrderExecution::Limit {
            price: Decimal::from(100),
            time_in_force: OrderTif::Gtc,
        },
        cloid: None,
        liquidation_id: None,
    });
    let state = PlaceHyperliquidPerpOrderState {
        trading_enabled: true,
        next_order_sequence: 8,
        min_order_size: Decimal::ONE,
        market_symbol: symbol,
        margin_balance: balance(owner, 7, Coin::USDT, 100, 0),
        position: position(5, owner, Decimal::ZERO),
    };
    let mut changed = PlaceHyperliquidPerpOrderChanges::preallocated();
    // When 提交名义价值 100 的开仓买单。
    measure(
        arena,
        PlaceHyperliquidPerpOrderUseCase,
        &cmd,
        &state,
        &mut changed,
        &[0, 0],
        |changed| {
            // Then 创建待处理订单并冻结 20 保证金。
            let order = &changed.created_order.as_ref().unwrap().comon_order;
            assert_eq!(order.order_id, 8);
            assert_eq!(order.status, SpotOrderStatus::Pending);
            let margin = changed.updated_margin_balance.as_ref().unwrap();
            check_balance(margin.after(), 80, 20);
            check_event(margin.events());
        },
    );
}

#[test]
fn schedule_cancel_replaces_an_existing_deadline_without_allocating() {
    let arena = &::common_entity::Bump::with_capacity(131072);
    // Given 原撤单截止时间为 30000 毫秒。
    let owner = party("alice");
    let cmd = log(ScheduleHyperliquidCancelCmd {
        party_id: owner,
        cancel_at_ms: Some(20_000),
        now_ms: 10_000,
    });
    let mut scheduled_cancel = ScheduledCancel::new(owner);
    scheduled_cancel.replace(Some(30000), 10000).unwrap();
    let state = ScheduleHyperliquidCancelState { scheduled_cancel };
    let mut changed =
        ScheduleHyperliquidCancelChanges::preallocated(arena, state.scheduled_cancel.clone());
    // When 提前截止时间。
    measure(
        arena,
        ScheduleHyperliquidCancelUseCase,
        &cmd,
        &state,
        &mut changed,
        &[0],
        |changed| {
            // Then 新计划替换旧计划。
            assert_eq!(changed.changed_schedule.after().cancel_at_ms(), Some(20000));
            check_event(changed.changed_schedule.events());
        },
    );
    assert_stable(
        arena,
        ScheduleHyperliquidCancelUseCase,
        &cmd,
        &state,
        &mut changed,
    );
}

#[test]
fn settle_perp_trade_batch_with_a_trade_and_two_positions_reports_zero_allocations() {
    let arena = &::common_entity::Bump::with_capacity(131072);
    // Given 双方均为空仓。
    let cmd = log(SettleHyperliquidPerpTradeCmd {
        operator: party("operator"),
        settlement_batch_id: 1,
        trade_ids: vec![42],
    });
    let state = SettleHyperliquidPerpTradeState {
        trades: vec![perp_trade(42, "alice", "bob")],
        positions: vec![
            position(5, party("alice"), Decimal::ZERO),
            position(6, party("bob"), Decimal::ZERO),
        ],
        margin_balances: vec![],
    };
    let mut changed = SettleHyperliquidPerpTradeChanges {
        changed_positions: Vec::with_capacity(2),
        changed_margin_balances: Vec::with_capacity(2),
        changed_trades: Vec::with_capacity(1),
        events: Vec::with_capacity(5),
    };
    // When 结算一笔买入成交。
    measure(
        arena,
        SettleHyperliquidPerpTradeUseCase,
        &cmd,
        &state,
        &mut changed,
        &[0, 1, 2],
        |changed| {
            // Then 成交已结算，双方持仓方向相反。
            let trade = changed.changed_trades[0].after();
            assert_eq!(trade.trade_base.trade_id, 42);
            assert_eq!(trade.state, PerpTradeV3State::Settled);
            assert_eq!(changed.changed_positions.len(), 2);
            for (owner, size) in [
                (party("alice"), Decimal::ONE),
                (party("bob"), -Decimal::ONE),
            ] {
                let pos = changed
                    .changed_positions
                    .iter()
                    .find(|p| p.after().party_id() == &owner)
                    .unwrap();
                assert_eq!(pos.after().signed_size(), size);
                assert_eq!(pos.after().entry_price(), Decimal::from(100));
                check_event(pos.events());
            }
        },
    );
}

#[test]
fn trigger_scheduled_cancel_cancels_a_nonempty_perp_order_set_without_allocating() {
    let arena = &::common_entity::Bump::with_capacity(131072);
    // Given 账户有一笔未成交的永续卖单。
    let owner = party("alice");
    let mut schedule = ScheduledCancel::new(owner);
    schedule.replace(Some(20_000), 10_000).unwrap();
    let cmd = log(TriggerScheduledCancelCmd {
        party_id: owner,
        now_ms: 20_000,
    });
    let state = TriggerScheduledCancelState {
        scheduled_cancel: schedule,
        spot_orders: vec![],
        spot_balances: vec![],
        perp_orders: vec![perp_order("alice", 1, OrderSide::Sell, 100, 1)],
    };
    let mut changed = TriggerScheduledCancelChanges::preallocated(arena, &state);
    // When 到达撤单截止时间。
    measure(
        arena,
        TriggerScheduledCancelUseCase,
        &cmd,
        &state,
        &mut changed,
        &[0, 1],
        |changed| {
            // Then 订单取消且计划清除。
            let [order] = changed.canceled_perp_orders.as_slice() else {
                panic!("应撤销一笔订单")
            };
            assert_eq!(order.after().comon_order.order_id, 1);
            assert_eq!(order.after().comon_order.status, SpotOrderStatus::Canceled);
            assert_eq!(changed.changed_schedule.after().cancel_at_ms(), None);
            check_event(order.events());
        },
    );
}

#[test]
fn update_perp_leverage_returns_a_position_change_without_allocating() {
    let arena = &::common_entity::Bump::with_capacity(131072);
    // Given 全仓多头使用五倍杠杆。
    let owner = party("alice");
    let symbol = Symbol::new(1, Coin::BTC, Coin::USDT);
    let cmd = log(UpdateHyperliquidPerpLeverageCmd {
        party_id: owner,
        symbol,
        margin_mode: MarginModeV3::Cross,
        leverage: Decimal::from(10),
    });
    let state = UpdateHyperliquidPerpLeverageState {
        position: position(5, owner, Decimal::ONE),
    };
    let mut changed =
        UpdateHyperliquidPerpLeverageChanges::preallocated(arena, state.position.clone());
    // When 调整为十倍杠杆。
    measure(
        arena,
        UpdateHyperliquidPerpLeverageUseCase,
        &cmd,
        &state,
        &mut changed,
        &[0],
        |changed| {
            // Then 杠杆更新且仓位数量不变。
            assert_eq!(
                changed.changed_position.after().leverage(),
                Decimal::from(10)
            );
            assert_eq!(changed.changed_position.after().signed_size(), Decimal::ONE);
            check_event(changed.changed_position.events());
        },
    );
    assert_stable(
        arena,
        UpdateHyperliquidPerpLeverageUseCase,
        &cmd,
        &state,
        &mut changed,
    );
}

#[test]
fn settle_perp_funding_for_a_position_reports_zero_allocations() {
    let arena = &::common_entity::Bump::with_capacity(131072);
    // Given 多头名义价值 100 USDC。
    let owner = party("alice");
    let symbol = Symbol::new(1, Coin::BTC, Coin::USDC);
    let cmd = log(SettleHyperliquidPerpFundingCmd {
        operator: party("operator"),
        funding_batch_id: 1,
        funding_time: 100,
        settled_at: 200,
        symbol,
        oracle_price: Decimal::from(100),
        funding_rate: FundingRate::new(Decimal::new(1, 2)).unwrap(),
        position_ids: vec![5],
    });
    let state = SettleHyperliquidPerpFundingState {
        positions: vec![position(5, owner, Decimal::ONE)],
        margin_balances: vec![balance(owner, 7, Coin::USDC, 100, 0)],
        settled_position_ids: vec![],
        margin_mode: MarginModeV3::Cross,
    };
    let mut changed = SettleHyperliquidPerpFundingChanges {
        created_fundings: Vec::with_capacity(1),
        changed_positions: Vec::with_capacity(2),
        changed_margin_balances: Vec::with_capacity(2),
        events: Vec::with_capacity(5),
    };
    // When 按 1% 正费率结算资金费。
    measure(
        arena,
        SettleHyperliquidPerpFundingUseCase,
        &cmd,
        &state,
        &mut changed,
        &[0, 0, 0],
        |changed| {
            // Then 多头支付 1 USDC。
            let funding = &changed.created_fundings[0];
            assert_eq!(funding.party_id(), &owner);
            assert_eq!(funding.usdc(), -Decimal::ONE);
            check_balance(changed.changed_margin_balances[0].after(), 99, 0);
            assert_eq!(
                changed.changed_positions[0].after().cum_funding().all_time,
                -Decimal::ONE
            );
        },
    );
}

#[test]
fn generate_spot_klines_from_two_nonempty_trades_reports_zero_allocations() {
    let arena = &::common_entity::Bump::with_capacity(131072);
    // Given 同一时间段依次成交 100 和 101。
    let symbol = Symbol::new(1, Coin::BTC, Coin::USDT);
    let make_trade = |id, created_at, price| SpotTradeV3 {
        comon_trade: TradeBase {
            trade_id: id,
            symbol,
            taker_party: party("alice"),
            maker_party: party("bob"),
            taker_order_id: id,
            maker_order_id: id + 10,
            taker_side: OrderSide::Buy,
            price: Decimal::from(price),
            size: Decimal::ONE,
            taker_fee: Decimal::ZERO,
            maker_fee: Decimal::ZERO,
            created_at,
            updated_at: created_at,
            version: 1,
        },
        settlement_status: SpotTradeSettlementStatus::Settled,
        lsn: 1,
        command_index: 0,
    };
    let cmd = log(GenerateSpotKlinesFromHistoricalTradesCmd {
        party_id: "alice".into(),
        symbol,
        interval_ns: 100,
        range_start_ns: 0,
        range_end_ns: 1_000,
    });
    let state = GenerateSpotKlinesFromHistoricalTradesState {
        trades: vec![make_trade(1, 110, 100), make_trade(2, 120, 101)],
    };
    let mut changed = GenerateSpotKlinesFromHistoricalTradesChanges {
        created_klines: Vec::with_capacity(1),
        events: Vec::with_capacity(5),
    };
    // When 聚合两笔成交。
    measure(
        arena,
        GenerateSpotKlinesFromHistoricalTradesUseCase,
        &cmd,
        &state,
        &mut changed,
        &[0],
        |changed| {
            // Then 开低为 100，收高为 101，成交额为 201。
            let [k] = changed.created_klines.as_slice() else {
                panic!("应生成一根 K 线")
            };
            assert_eq!((k.open_time_ns, k.trade_count), (100, 2));
            assert_eq!(
                (k.open_price, k.low_price),
                (Decimal::from(100), Decimal::from(100))
            );
            assert_eq!(
                (k.close_price, k.high_price),
                (Decimal::from(101), Decimal::from(101))
            );
            assert_eq!(
                (k.volume_base, k.volume_quote),
                (Decimal::from(2), Decimal::from(201))
            );
            assert_eq!(changed.events[0].lsn, cmd.lsn());
        },
    );
}

#[test]
fn cancel_spot_order_computes_order_and_balance_changes_without_allocating() {
    let arena = &::common_entity::Bump::with_capacity(131072);
    // Given 买单已冻结 100 USDT。
    let owner = party("alice");
    let order = spot_order(
        owner,
        42,
        SpotOrderStatus::Open,
        OrderSide::Buy,
        Decimal::from(100),
    );
    let state = CancelSpotOrderFsmV3State {
        order,
        balance: balance(owner, 7, Coin::USDT, 0, 100),
    };
    let cmd = log(CancelSpotOrderFsmV3Cmd {
        order_id: example_core_entity::common::identifiers::OrderId::Oid(42),
    });
    let mut changed = CancelSpotOrderFsmV3Changes::preallocated(arena, &state);
    // When 撤销挂单。
    measure(
        arena,
        CancelSpotOrderFsmV3UseCase,
        &cmd,
        &state,
        &mut changed,
        &[0, 1],
        |changed| {
            // Then 订单取消并解冻全部本金。
            assert_eq!(changed.order.after().status(), SpotOrderStatus::Canceled);
            let balance = changed.balance.as_ref().unwrap();
            check_balance(balance.after(), 100, 0);
            check_event(changed.order.events());
            check_event(balance.events());
            assert_eq!(balance.events()[0].command_index, 1);
        },
    );
    assert_stable(
        arena,
        CancelSpotOrderFsmV3UseCase,
        &cmd,
        &state,
        &mut changed,
    );
    let before = (arena.allocated_bytes(), arena.chunk_capacity());
    let pending = CancelSpotOrderFsmV3State {
        order: spot_order(
            owner,
            42,
            SpotOrderStatus::Pending,
            OrderSide::Buy,
            Decimal::ZERO,
        ),
        balance: state.balance,
    };
    let invalid = CancelSpotOrderFsmV3State {
        order: state.order,
        balance: balance(owner, 7, Coin::USDT, 0, 0),
    };
    let mut cancel = |given: &CancelSpotOrderFsmV3State| {
        CancelSpotOrderFsmV3UseCase
            .compute_state_changed_into(arena, &cmd, given, &mut changed)
            .map(|()| changed.balance.is_some())
    };
    assert!(cancel(&invalid).is_err());
    assert!(!cancel(&pending).unwrap());
    assert!(cancel(&state).unwrap());
    assert!(!cancel(&pending).unwrap());
    assert!(cancel(&state).unwrap());
    assert_eq!(before, (arena.allocated_bytes(), arena.chunk_capacity()));
    check_balance(changed.balance.as_ref().unwrap().after(), 100, 0);
    check_event(changed.order.events());
}

#[test]
fn place_spot_order_pipeline_creates_a_resting_order_without_allocating() {
    let arena = &::common_entity::Bump::with_capacity(131072);
    // Given 账户可用 200 USDT 且没有对手单。
    let owner = party("alice");
    let symbol = Symbol::new(1, Coin::BTC, Coin::USDT);
    let cmd = log(PlaceSpotOrderPipelineV2Cmd {
        party_id: owner,
        order_id: 8,
        symbol,
        side: OrderSide::Buy,
        price: Decimal::from(100),
        size: Decimal::ONE,
        order_type: OrderType::Limit { tif: OrderTif::Gtc },
        relation: OrderGroupRelation::Standalone,
        cloid: None,
        fee_bps: 0,
    });
    let state = PlaceSpotOrderPipelineV2State {
        maker_orders: vec![],
        base_balances: BTreeMap::from([(owner, balance(owner, 7, Coin::BTC, 0, 0))]),
        quote_balances: BTreeMap::from([(owner, balance(owner, 7, Coin::USDT, 200, 0))]),
        trade_id_start: 100,
        maker_fee_bps: 0,
        taker_fee_bps: 0,
    };
    let mut changed = PlaceSpotOrderPipelineV2Changes::Empty;
    assert!(::common_entity::ReplayableEntityChanged::replayable_events(&changed).is_empty());
    // When 提交限价买单。
    measure(
        arena,
        PlaceSpotOrderPipelineV2UseCase,
        &cmd,
        &state,
        &mut changed,
        &[0, 1, 2],
        |changed| {
            // Then 创建订单并冻结 100 USDT 后挂单。
            let PlaceSpotOrderPipelineV2Changes::Resting {
                created_order,
                frozen,
            } = changed
            else {
                panic!("应保留挂单")
            };
            assert_eq!(created_order.order.after().order_base().order_id, 8);
            assert_eq!(created_order.order.event().lsn, cmd.lsn());
            assert_eq!(frozen.order.after().status(), SpotOrderStatus::Open);
            check_balance(frozen.balance.after(), 100, 100);
            check_event(frozen.balance.events());
        },
    );
    let mut ioc = cmd.payload().clone();
    ioc.order_type = OrderType::Limit { tif: OrderTif::Ioc };
    PlaceSpotOrderPipelineV2UseCase
        .compute_state_changed_into(arena, &log(ioc), &state, &mut changed)
        .unwrap();
    assert!(matches!(
        changed,
        PlaceSpotOrderPipelineV2Changes::Rejected { .. }
    ));
    PlaceSpotOrderPipelineV2UseCase
        .compute_state_changed_into(arena, &cmd, &state, &mut changed)
        .unwrap();
    assert!(matches!(
        changed,
        PlaceSpotOrderPipelineV2Changes::Resting { .. }
    ));
}

#[test]
fn unfreeze_order_module_measures_its_pending_order_transition() {
    let arena = &::common_entity::Bump::with_capacity(131072);
    // Given 私有 unfreeze_4_order 内核只接受 Pending 订单。
    let owner = party("alice");
    let cmd = log(unfreeze::UnFreezeSpotOrderV2Cmd { order_id: 42 });
    let state = unfreeze::UnFreezeSpotOrderV2State {
        order: spot_order(
            owner,
            42,
            SpotOrderStatus::Pending,
            OrderSide::Buy,
            Decimal::ZERO,
        ),
        balance: balance(owner, 7, Coin::USDT, 150, 0),
    };
    let mut changed = unfreeze::UnFreezeSpotOrderV2AfterChanges {
        balance: updated(arena, &state.balance),
    };
    // When 调用清单中同名的另一个 Freeze4SpotOrderV2UseCase。
    measure(
        arena,
        unfreeze::Freeze4SpotOrderV2UseCase,
        &cmd,
        &state,
        &mut changed,
        &[0],
        |changed| {
            // Then 当前实现发出 Freeze 命令，实际解冻由 Open 撤单场景验证。
            check_balance(changed.balance.after(), 50, 100);
            check_event(changed.balance.events());
        },
    );
    assert_stable(
        arena,
        unfreeze::Freeze4SpotOrderV2UseCase,
        &cmd,
        &state,
        &mut changed,
    );
}

#[test]
fn cancel_pending_spot_order_emits_only_order_event_without_freeing_buffers() {
    let arena = &::common_entity::Bump::with_capacity(131072);
    // Given 待处理买单尚未冻结本金，调用方已备好两种事件槽。
    let owner = party("alice");
    let cmd = log(CancelSpotOrderFsmV3Cmd {
        order_id: example_core_entity::common::identifiers::OrderId::Oid(42),
    });
    let state = CancelSpotOrderFsmV3State {
        order: spot_order(
            owner,
            42,
            SpotOrderStatus::Pending,
            OrderSide::Buy,
            Decimal::ZERO,
        ),
        balance: balance(owner, 7, Coin::USDT, 150, 0),
    };
    let mut changed = CancelSpotOrderFsmV3Changes::preallocated(arena, &state);
    // When 撤销待处理买单。
    measure(
        arena,
        CancelSpotOrderFsmV3UseCase,
        &cmd,
        &state,
        &mut changed,
        &[0],
        |changed| {
            // Then 只产生订单取消事件。
            assert_eq!(changed.order.after().status(), SpotOrderStatus::Canceled);
            check_event(changed.order.events());
            assert!(changed.balance.is_none());
        },
    );
}

#[test]
fn liquidation_places_a_reduce_only_sell_for_a_long_position_without_allocating() {
    let arena = &::common_entity::Bump::with_capacity(131072);
    use ::common_entity::fsm_v3::FsmKernel;
    use example_core_entity::clearinghouse::perp_clearinghouse_state_v3::{
        CrossPositionInput, PerpClearinghouseStateV3,
    };
    use example_core_entity::entity::perp::trade::position_v4::{
        FillSource, Leverage, MarginMode, PositionEvent, PositionFill, PositionV4,
    };
    use example_core_use_case::derivatives::hyperliquid_perp::{
        LiquidationCmd, LiquidationState, PerpLiquidation, PlaceOnlySpotOrderV3AfterChanges,
    };

    // Given 多头权益为 4，维持保证金为 5，处于普通强平区间。
    let owner = party("alice");
    let mark = Decimal::from(100);
    let rate = Decimal::new(5, 2);
    let margin = balance(owner, 7, Coin::USDC, 4, 0);
    let empty = PositionV4::new(
        5,
        7,
        Coin::BTC,
        Leverage {
            leverage_type: MarginMode::Cross,
            value: 5,
            raw_usd: None,
        },
        1,
    )
    .unwrap();
    let fill = log(PositionEvent::TradeFilled {
        fill: PositionFill {
            signed_quantity: Decimal::ONE,
            price: mark,
            source: FillSource::Regular,
        },
        logical_ts: 2,
        lsn: 2,
    });
    let mut long = empty.clone();
    empty
        .derive_transition_into_unchecked(fill.metadata(), fill.payload().clone(), &mut long)
        .unwrap();
    let clearinghouse_state = PerpClearinghouseStateV3::build(
        margin.clone(),
        vec![CrossPositionInput {
            position: long,
            mark_price: mark,
            maintenance_margin_rate: rate,
        }],
        200,
    )
    .unwrap();
    let order_state = PlaceHyperliquidPerpOrderState {
        trading_enabled: true,
        next_order_sequence: 8,
        min_order_size: Decimal::ONE,
        market_symbol: Symbol::new(1, Coin::BTC, Coin::USDC),
        margin_balance: margin,
        position: position(5, owner, Decimal::ONE),
    };
    let state = LiquidationState {
        clearinghouse_state,
        order_states: BTreeMap::from([("BTC".into(), order_state)]),
    };
    let cmd = log(LiquidationCmd {
        liquidation_id: "liq-1".into(),
        mark_prices: BTreeMap::from([("BTC".into(), mark)]),
        maintenance_margin_rate: rate,
    });
    let mut changed = PlaceOnlySpotOrderV3AfterChanges::NoAction;
    // When 按标记价格触发清算。
    measure(
        arena,
        PerpLiquidation,
        &cmd,
        &state,
        &mut changed,
        &[0],
        |changed| {
            // Then 生成一笔仅减仓的反向卖单。
            let PlaceOnlySpotOrderV3AfterChanges::Orders {
                liquidation_id,
                orders,
            } = changed
            else {
                panic!("应进入下单强平分支")
            };
            assert_eq!(liquidation_id, "liq-1");
            let [change] = orders.as_slice() else {
                panic!("应有一笔强平单")
            };
            let order = change.created_order.as_ref().unwrap();
            assert!(order.reduce_only && order.is_liquidation);
            assert_eq!(order.comon_order.side, OrderSide::Sell);
            assert_eq!(order.comon_order.size, Decimal::ONE);
            assert_eq!(change.events[0].lsn, cmd.lsn());
        },
    );
}

fn assert_stable<'a, K: UseCaseV3>(
    arena: &'a ::common_entity::Bump,
    k: K,
    cmd: &LogEntry<K::Command>,
    state: &K::StateGiven,
    changed: &mut K::StateChanged<'a>,
) where
    K::Error: std::fmt::Debug,
{
    let before = (arena.allocated_bytes(), arena.chunk_capacity());
    for _ in 0..10_000 {
        k.compute_state_changed_into(arena, black_box(cmd), state, black_box(&mut *changed))
            .unwrap();
    }
    assert_eq!(before, (arena.allocated_bytes(), arena.chunk_capacity()));
}
