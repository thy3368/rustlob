#![cfg(feature = "allocation-contract")]

use std::collections::BTreeMap;
use std::hint::black_box;
use std::sync::Mutex;

use ::common_entity::harness::alloc_guard::{self, Guard};
use ::common_entity::{
    LogEntry, LogEntrySequencer, ReplayableDomainEvent, TrackDiff, UpdatedEntityEvents, UseCaseV3,
    UseCaseV3Kernel,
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
static TEST_LOCK: Mutex<()> = Mutex::new(());

fn measure<T>(name: &str, compute: impl FnOnce() -> T) -> T {
    alloc_guard::reset();
    alloc_guard::enable();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(compute));
    let (count, bytes) = alloc_guard::snapshot();
    alloc_guard::disable();
    if let Err(payload) = result {
        eprintln!(
            "{name}: panic during unchecked compute; {count} allocations, {bytes} added bytes"
        );
        std::panic::resume_unwind(payload);
    }
    let result = result.expect("panic handled above");
    assert_eq!(count, 0, "{name}: {count} 次分配，新增 {bytes} 字节");
    assert_eq!(bytes, 0, "{name}: {count} 次分配，新增 {bytes} 字节");
    result
}

fn log<T>(payload: T) -> LogEntry<T> {
    LogEntrySequencer::from_metadata_with_topic_at(1, 2, 100, 0, 200, 0, "alice".into(), payload)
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

fn position(owner: PartyId, signed_size: Decimal) -> PerpPositionV3 {
    PerpPositionV3::new(
        5,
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
            owner: owner.into(),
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
            taker_party: taker.into(),
            maker_party: maker.into(),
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
    let _lock = TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let cmd = log(DepositQuoteCmd {
        party_id: "alice".into(),
        amount: 10,
    });
    let state = DepositQuoteState {
        quote_balance: balance("alice".into(), 7, Coin::USDT, 100, 0),
    };
    let mut changed = DepositQuoteChanges::preallocated(state.quote_balance.clone());
    DepositQuoteUseCase.check_command(&cmd).unwrap();
    DepositQuoteUseCase
        .validate_state_given(&cmd, &state)
        .unwrap();
    let result = measure("DepositQuoteUseCase", || {
        DepositQuoteUseCase.compute_state_changed_only_into_unchecked(
            black_box(&cmd),
            black_box(&state),
            black_box(&mut changed),
        )
    });
    result.unwrap();
    assert_eq!(
        changed.updated_quote_balance.after().available(),
        Decimal::from(110)
    );
}

#[test]
fn withdraw_quote_computes_a_debited_balance_without_allocating() {
    let _lock = TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let cmd = log(WithdrawQuoteCmd {
        party_id: "alice".into(),
        amount: 10,
    });
    let state = WithdrawQuoteState {
        quote_balance: balance("alice".into(), 7, Coin::USDT, 100, 0),
    };
    let mut changed = WithdrawQuoteChanges::preallocated(state.quote_balance.clone());
    WithdrawQuoteUseCase.check_command(&cmd).unwrap();
    WithdrawQuoteUseCase
        .validate_state_given(&cmd, &state)
        .unwrap();
    let result = measure("WithdrawQuoteUseCase", || {
        WithdrawQuoteUseCase.compute_state_changed_only_into_unchecked(
            black_box(&cmd),
            black_box(&state),
            black_box(&mut changed),
        )
    });
    result.unwrap();
    assert_eq!(
        changed.updated_quote_balance.after().available(),
        Decimal::from(90)
    );
}

fn spot_order(
    owner: PartyId,
    id: u64,
    status: SpotOrderStatus,
    side: OrderSide,
    frozen: Decimal,
) -> SpotOrderV7 {
    use example_core_entity::account::symbol::Symbol as SpotSymbol;
    SpotOrderV7::from_record(OrderBase {
        owner,
        order_id: id,
        symbol: SpotSymbol::new(1, Coin::BTC, Coin::USDT),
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
    let _lock = TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let owner = PartyId::new("alice").expect("valid static party id");
    let state = FreezeSpotOrderV2State {
        order: spot_order(
            owner.clone(),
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
        event: ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0),
    };
    changed
        .event
        .field_changes
        .reserve(BalanceV2::MAX_FIELD_CHANGES);
    Freeze4SpotOrderV2UseCase.check_command(&cmd).unwrap();
    Freeze4SpotOrderV2UseCase
        .validate_state_given(&cmd, &state)
        .unwrap();
    let result = measure("Freeze4SpotOrderV2UseCase", || {
        Freeze4SpotOrderV2UseCase.compute_state_changed_only_into_unchecked(
            black_box(&cmd),
            black_box(&state),
            black_box(&mut changed),
        )
    });
    result.unwrap();
    assert_eq!(changed.balance_after.frozen(), Decimal::from(100));
}

#[test]
fn unfreeze_and_pay_spot_trade_updates_all_four_participant_balances_without_allocating() {
    let _lock = TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let buyer = PartyId::new("buyer").expect("valid static party id");
    let seller = PartyId::new("seller").expect("valid static party id");
    let trade = SpotTradeV3 {
        comon_trade: TradeBase {
            trade_id: 42,
            symbol: Symbol::new(1, Coin::BTC, Coin::USDT),
            taker_party: buyer.clone(),
            maker_party: seller.clone(),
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
        buyer_base_balance: balance(buyer.clone(), 7, Coin::BTC, 0, 0),
        buyer_quote_balance: balance(buyer, 7, Coin::USDT, 0, 100),
        seller_base_balance: balance(seller.clone(), 8, Coin::BTC, 0, 1),
        seller_quote_balance: balance(seller, 8, Coin::USDT, 0, 0),
    };
    let cmd = log(UnFreezeSpotOrderV2Cmd { trade_id: 42 });
    let mut changed = UnFreezeSpotOrderV2AfterChanges::preallocated(&state);
    UnFreeze4SpotOrderV2UseCase.check_command(&cmd).unwrap();
    UnFreeze4SpotOrderV2UseCase
        .validate_state_given(&cmd, &state)
        .unwrap();
    let result = measure("UnFreeze4SpotOrderV2UseCase", || {
        UnFreeze4SpotOrderV2UseCase.compute_state_changed_only_into_unchecked(
            black_box(&cmd),
            black_box(&state),
            black_box(&mut changed),
        )
    });
    result.unwrap();
    assert_eq!(
        changed.trade.after().settlement_status,
        SpotTradeSettlementStatus::Settled
    );
}

#[test]
fn match_perp_order_with_a_nonempty_maker_set_reports_zero_allocations() {
    let _lock = TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let cmd = log(MatchHyperliquidPerpOrderCmd {
        operator: "operator".into(),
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
    let mut taker_event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
    taker_event
        .field_changes
        .reserve(PerpOrderV3::MAX_FIELD_CHANGES);
    let mut changed = MatchHyperliquidPerpOrderChanges {
        created_trades: Vec::new(),
        updated_maker_orders: Vec::new(),
        updated_taker_order: UpdatedEntityEvents::from_event_slots(
            state.taker_order.clone(),
            vec![taker_event],
        ),
    };
    MatchHyperliquidPerpOrderUseCase
        .check_command(&cmd)
        .unwrap();
    MatchHyperliquidPerpOrderUseCase
        .validate_state_given(&cmd, &state)
        .unwrap();
    let result = measure("MatchHyperliquidPerpOrderUseCase", || {
        MatchHyperliquidPerpOrderUseCase.compute_state_changed_only_into_unchecked(
            black_box(&cmd),
            black_box(&state),
            black_box(&mut changed),
        )
    });
    result.unwrap();
    assert_eq!(changed.created_trades.len(), 1);
}

#[test]
fn place_perp_order_computes_order_and_margin_without_allocating() {
    let _lock = TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let owner = PartyId::new("alice").expect("valid static party id");
    let symbol = Symbol::new(1, Coin::BTC, Coin::USDT);
    let cmd = log(PlaceHyperliquidPerpOrderCmd {
        party_id: owner.clone(),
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
        margin_balance: balance(owner.clone(), 7, Coin::USDT, 100, 0),
        position: position(owner, Decimal::ZERO),
    };
    let mut changed = PlaceHyperliquidPerpOrderChanges {
        created_order: perp_order("alice", 8, OrderSide::Buy, 100, 1),
        updated_margin_balance: None,
        events: Vec::new(),
    };
    PlaceHyperliquidPerpOrderUseCase
        .check_command(&cmd)
        .unwrap();
    PlaceHyperliquidPerpOrderUseCase
        .validate_state_given(&cmd, &state)
        .unwrap();
    let result = measure("PlaceHyperliquidPerpOrderUseCase", || {
        PlaceHyperliquidPerpOrderUseCase.compute_state_changed_only_into_unchecked(
            black_box(&cmd),
            black_box(&state),
            black_box(&mut changed),
        )
    });
    result.unwrap();
    assert_eq!(changed.created_order.comon_order.order_id, 8);
}

#[test]
fn schedule_cancel_replaces_an_existing_deadline_without_allocating() {
    let _lock = TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let owner = PartyId::new("alice").expect("valid static party id");
    let cmd = log(ScheduleHyperliquidCancelCmd {
        party_id: owner.clone(),
        cancel_at_ms: Some(20_000),
        now_ms: 10_000,
    });
    let state = ScheduleHyperliquidCancelState {
        scheduled_cancel: ScheduledCancel::new(owner),
    };
    let mut changed =
        ScheduleHyperliquidCancelChanges::preallocated(state.scheduled_cancel.clone());
    ScheduleHyperliquidCancelUseCase
        .check_command(&cmd)
        .unwrap();
    ScheduleHyperliquidCancelUseCase
        .validate_state_given(&cmd, &state)
        .unwrap();
    let result = measure("ScheduleHyperliquidCancelUseCase", || {
        ScheduleHyperliquidCancelUseCase.compute_state_changed_only_into_unchecked(
            black_box(&cmd),
            black_box(&state),
            black_box(&mut changed),
        )
    });
    result.unwrap();
    assert_eq!(
        changed.changed_schedule.after().cancel_at_ms(),
        Some(20_000)
    );
}

#[test]
fn settle_perp_trade_batch_with_a_trade_and_two_positions_reports_zero_allocations() {
    let _lock = TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let cmd = log(SettleHyperliquidPerpTradeCmd {
        operator: "operator".into(),
        settlement_batch_id: 1,
        trade_ids: vec![42],
    });
    let state = SettleHyperliquidPerpTradeState {
        trades: vec![perp_trade(42, "alice", "bob")],
        positions: vec![
            position("alice".into(), Decimal::ZERO),
            position("bob".into(), Decimal::ZERO),
        ],
        margin_balances: vec![],
    };
    let mut changed = SettleHyperliquidPerpTradeChanges {
        changed_positions: vec![],
        changed_margin_balances: vec![],
        changed_trades: vec![],
        events: vec![],
    };
    SettleHyperliquidPerpTradeUseCase
        .check_command(&cmd)
        .unwrap();
    SettleHyperliquidPerpTradeUseCase
        .validate_state_given(&cmd, &state)
        .unwrap();
    let result = measure("SettleHyperliquidPerpTradeUseCase", || {
        SettleHyperliquidPerpTradeUseCase.compute_state_changed_only_into_unchecked(
            black_box(&cmd),
            black_box(&state),
            black_box(&mut changed),
        )
    });
    result.unwrap();
    assert_eq!(changed.changed_trades.len(), 1);
}

#[test]
fn trigger_scheduled_cancel_cancels_a_nonempty_perp_order_set_without_allocating() {
    let _lock = TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let owner = PartyId::new("alice").expect("valid static party id");
    let mut schedule = ScheduledCancel::new(owner.clone());
    schedule.replace(Some(20_000), 10_000).unwrap();
    let cmd = log(TriggerScheduledCancelCmd {
        party_id: owner.clone(),
        now_ms: 20_000,
    });
    let state = TriggerScheduledCancelState {
        scheduled_cancel: schedule,
        spot_orders: vec![],
        spot_balances: vec![],
        perp_orders: vec![perp_order("alice", 1, OrderSide::Sell, 100, 1)],
    };
    let mut changed = TriggerScheduledCancelChanges::preallocated(&state);
    TriggerScheduledCancelUseCase.check_command(&cmd).unwrap();
    TriggerScheduledCancelUseCase
        .validate_state_given(&cmd, &state)
        .unwrap();
    let result = measure("TriggerScheduledCancelUseCase", || {
        TriggerScheduledCancelUseCase.compute_state_changed_only_into_unchecked(
            black_box(&cmd),
            black_box(&state),
            black_box(&mut changed),
        )
    });
    result.unwrap();
    assert_eq!(changed.canceled_perp_orders.len(), 1);
}

#[test]
fn update_perp_leverage_reuses_a_preallocated_position_change_without_allocating() {
    let _lock = TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let owner = PartyId::new("alice").expect("valid static party id");
    let symbol = Symbol::new(1, Coin::BTC, Coin::USDT);
    let cmd = log(UpdateHyperliquidPerpLeverageCmd {
        party_id: owner.clone(),
        symbol,
        margin_mode: MarginModeV3::Cross,
        leverage: Decimal::from(10),
    });
    let state = UpdateHyperliquidPerpLeverageState {
        position: position(owner, Decimal::ONE),
    };
    let mut changed = UpdateHyperliquidPerpLeverageChanges::preallocated(state.position.clone());
    UpdateHyperliquidPerpLeverageUseCase
        .check_command(&cmd)
        .unwrap();
    UpdateHyperliquidPerpLeverageUseCase
        .validate_state_given(&cmd, &state)
        .unwrap();
    let result = measure("UpdateHyperliquidPerpLeverageUseCase", || {
        UpdateHyperliquidPerpLeverageUseCase.compute_state_changed_only_into_unchecked(
            black_box(&cmd),
            black_box(&state),
            black_box(&mut changed),
        )
    });
    result.unwrap();
    assert_eq!(
        changed.changed_position.after().leverage(),
        Decimal::from(10)
    );
}

#[test]
fn settle_perp_funding_for_a_position_reports_zero_allocations() {
    let _lock = TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let owner = PartyId::new("alice").expect("valid static party id");
    let symbol = Symbol::new(1, Coin::BTC, Coin::USDC);
    let cmd = log(SettleHyperliquidPerpFundingCmd {
        operator: "operator".into(),
        funding_batch_id: 1,
        funding_time: 100,
        settled_at: 200,
        symbol,
        oracle_price: Decimal::from(100),
        funding_rate: FundingRate::zero(),
        position_ids: vec![5],
    });
    let state = SettleHyperliquidPerpFundingState {
        positions: vec![position(owner, Decimal::ONE)],
        margin_balances: vec![],
        settled_position_ids: vec![],
        margin_mode: MarginModeV3::Cross,
    };
    let mut changed = SettleHyperliquidPerpFundingChanges {
        created_fundings: vec![],
        changed_positions: vec![],
        changed_margin_balances: vec![],
        events: vec![],
    };
    SettleHyperliquidPerpFundingUseCase
        .check_command(&cmd)
        .unwrap();
    SettleHyperliquidPerpFundingUseCase
        .validate_state_given(&cmd, &state)
        .unwrap();
    let result = measure("SettleHyperliquidPerpFundingUseCase", || {
        SettleHyperliquidPerpFundingUseCase.compute_state_changed_only_into_unchecked(
            black_box(&cmd),
            black_box(&state),
            black_box(&mut changed),
        )
    });
    result.unwrap();
    assert_eq!(changed.created_fundings.len(), 1);
}

#[test]
fn generate_spot_klines_from_two_nonempty_trades_reports_zero_allocations() {
    let _lock = TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let symbol = Symbol::new(1, Coin::BTC, Coin::USDT);
    let make_trade = |id, created_at, price| SpotTradeV3 {
        comon_trade: TradeBase {
            trade_id: id,
            symbol,
            taker_party: "alice".into(),
            maker_party: "bob".into(),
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
        created_klines: vec![],
        events: vec![],
    };
    GenerateSpotKlinesFromHistoricalTradesUseCase
        .check_command(&cmd)
        .unwrap();
    GenerateSpotKlinesFromHistoricalTradesUseCase
        .validate_state_given(&cmd, &state)
        .unwrap();
    let result = measure("GenerateSpotKlinesFromHistoricalTradesUseCase", || {
        GenerateSpotKlinesFromHistoricalTradesUseCase.compute_state_changed_only_into_unchecked(
            black_box(&cmd),
            black_box(&state),
            black_box(&mut changed),
        )
    });
    result.unwrap();
    assert_eq!(changed.created_klines.len(), 1);
}

#[test]
fn cancel_spot_order_computes_order_and_balance_changes_without_allocating() {
    let _lock = TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let owner = PartyId::new("alice").expect("valid static party id");
    let order = spot_order(
        owner.clone(),
        42,
        SpotOrderStatus::Open,
        OrderSide::Buy,
        Decimal::from(100),
    );
    let state = CancelSpotOrderFsmV3State {
        order: order.clone(),
        balance: balance(owner, 7, Coin::USDT, 0, 100),
    };
    let cmd = LogEntrySequencer::from_metadata_with_topic(
        1,
        2,
        100,
        200,
        0,
        "alice".into(),
        CancelSpotOrderFsmV3Cmd {
            order_id: example_core_entity::common::identifiers::OrderId::Oid(42),
        },
    );
    let mut order_event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
    order_event
        .field_changes
        .reserve(SpotOrderV7::MAX_FIELD_CHANGES);
    let mut balance_event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
    balance_event
        .field_changes
        .reserve(BalanceV2::MAX_FIELD_CHANGES);
    let mut changed = CancelSpotOrderFsmV3Changes {
        order: UpdatedEntityEvents::from_event_slots(order, vec![order_event]),
        balance: Some(UpdatedEntityEvents::from_event_slots(
            state.balance.clone(),
            vec![balance_event],
        )),
    };
    CancelSpotOrderFsmV3UseCase.check_command(&cmd).unwrap();
    CancelSpotOrderFsmV3UseCase
        .validate_state_given(&cmd, &state)
        .unwrap();
    let result = measure("CancelSpotOrderFsmV3UseCase", || {
        CancelSpotOrderFsmV3UseCase.compute_state_changed_only_into_unchecked(
            black_box(&cmd),
            black_box(&state),
            black_box(&mut changed),
        )
    });
    result.unwrap();
    assert_eq!(changed.order.after().status(), SpotOrderStatus::Canceled);
}

#[test]
fn place_spot_order_pipeline_creates_a_resting_order_without_allocating() {
    let _lock = TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let owner = PartyId::new("alice").expect("valid static party id");
    let symbol = Symbol::new(1, Coin::BTC, Coin::USDT);
    let cmd = log(PlaceSpotOrderPipelineV2Cmd {
        party_id: owner.clone(),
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
        base_balances: BTreeMap::from([(
            owner.clone(),
            balance(owner.clone(), 7, Coin::BTC, 0, 0),
        )]),
        quote_balances: BTreeMap::from([(
            owner.clone(),
            balance(owner.clone(), 7, Coin::USDT, 200, 0),
        )]),
        trade_id_start: 100,
        maker_fee_bps: 0,
        taker_fee_bps: 0,
    };
    PlaceSpotOrderPipelineV2UseCase.check_command(&cmd).unwrap();
    PlaceSpotOrderPipelineV2UseCase
        .validate_state_given(&cmd, &state)
        .unwrap();
    let mut changed = PlaceSpotOrderPipelineV2Changes::Resting {
        created_order: example_core_use_case::PlaceSpotOrderPipeChanges {
            order: ::common_entity::CreatedEntityEvent::new(
                spot_order(
                    owner.clone(),
                    8,
                    SpotOrderStatus::Pending,
                    OrderSide::Buy,
                    Decimal::ZERO,
                ),
                ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0),
            ),
        },
        frozen: example_core_use_case::FreezeSpotOrderPipeChanges {
            order: UpdatedEntityEvents::from_event_slots(
                spot_order(
                    owner.clone(),
                    8,
                    SpotOrderStatus::Pending,
                    OrderSide::Buy,
                    Decimal::ZERO,
                ),
                vec![],
            ),
            balance: UpdatedEntityEvents::from_event_slots(
                state.quote_balances[&owner].clone(),
                vec![],
            ),
        },
    };
    let result = measure("PlaceSpotOrderPipelineV2UseCase", || {
        PlaceSpotOrderPipelineV2UseCase.compute_state_changed_only_into_unchecked(
            black_box(&cmd),
            black_box(&state),
            black_box(&mut changed),
        )
    });
    result.unwrap();
    assert!(matches!(
        changed,
        PlaceSpotOrderPipelineV2Changes::Resting { .. }
    ));
}
