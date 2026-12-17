#![cfg(feature = "allocation-contract")]

use common_entity::harness::alloc_guard::Guard;
use common_entity::{LogEntrySequencer, UseCaseV3};
use example_core_entity::account::coin::Coin;
use example_core_entity::account::symbol::Symbol;
use example_core_entity::common::identifiers::OrderId;
use example_core_entity::entity::common::PriceType;
use example_core_entity::entity::common::common_order::OrderBase;
use example_core_entity::{BalanceV2, OrderSide, OrderTif, PartyId, SpotOrderStatus, SpotOrderV7};
use example_core_use_case::{
    CancelSpotOrderFsmV3Changes, CancelSpotOrderFsmV3Cmd, CancelSpotOrderFsmV3State,
    CancelSpotOrderFsmV3UseCase,
};
use rust_decimal::Decimal;

#[global_allocator]
static GLOBAL: Guard = Guard;

#[test]
fn allocation_guard_is_installed() {
    common_entity::harness::alloc_guard::AllocationProbe::assert_installed();
}

fn check_cancel(
    arena: &common_entity::Bump,
    order: OrderBase,
    coin: Coin,
    frozen: u64,
    verify: impl FnOnce(&CancelSpotOrderFsmV3Changes),
) {
    let owner = PartyId::new("alice").unwrap();
    let state = CancelSpotOrderFsmV3State {
        order: SpotOrderV7::from_record(OrderBase {
            owner: owner.clone(),
            order_id: 42,
            symbol: Symbol::new(1, Coin::BTC, Coin::USDT),
            limit_px: Decimal::from(100),
            execution: PriceType::Limit,
            tif: OrderTif::Gtc,
            lsn: 10,
            ..order
        })
        .unwrap(),
        balance: BalanceV2::new(
            owner,
            7,
            u64::from(coin.index()),
            0,
            Decimal::from(frozen),
            10,
            1,
        ),
    };
    let cmd = LogEntrySequencer::from_metadata_with_topic(
        3,
        4,
        11,
        12,
        13,
        state.balance.party_id().to_owned(),
        CancelSpotOrderFsmV3Cmd {
            order_id: OrderId::Oid(42),
        },
    );
    let original_status = state.order.status();
    let mut changes = CancelSpotOrderFsmV3Changes::preallocated(arena, &state);
    common_entity::assert_zero_heap_activity!({
        CancelSpotOrderFsmV3UseCase.compute_state_changed_only_into(
            arena,
            &cmd,
            &state,
            &mut changes,
        )
    })
    .unwrap();
    assert_eq!(state.order.status(), original_status);

    assert_eq!(changes.order.after().status(), SpotOrderStatus::Canceled);
    let [event] = changes.order.events() else {
        panic!("应产生一个订单事件")
    };
    assert_eq!(event.command_index, 0);
    assert_eq!(event.lsn, cmd.lsn());
    assert!(!event.metadata().is_empty());
    verify(&changes);
}

fn assert_release(changes: &CancelSpotOrderFsmV3Changes, coin: Coin, amount: u64, remaining: u64) {
    let balance = changes.balance.as_ref().unwrap();
    assert_eq!(balance.after().coin_idx(), u64::from(coin.index()));
    assert_eq!(balance.after().available(), Decimal::from(amount));
    assert_eq!(balance.after().frozen(), Decimal::from(remaining));
    let [event] = balance.events() else {
        panic!("应产生一个余额事件")
    };
    assert_eq!(event.command_index, 1);
    assert_eq!(event.lsn, changes.order.events()[0].lsn);
    assert!(!event.metadata().is_empty());
}

fn open_buy() -> OrderBase {
    OrderBase {
        side: OrderSide::Buy,
        status: SpotOrderStatus::Open,
        size: Decimal::ONE,
        orig_size: Decimal::ONE,
        buy_quote_principal_frozen: Decimal::from(100),
        ..OrderBase::default()
    }
}

#[test]
fn open_buy_releases_quote() {
    let arena = &common_entity::Bump::with_capacity(16384);
    check_cancel(arena, open_buy(), Coin::USDT, 105, |changes| {
        assert_release(changes, Coin::USDT, 100, 5);
    });
}

#[test]
fn open_sell_releases_base() {
    let arena = &common_entity::Bump::with_capacity(16384);
    let order = OrderBase {
        side: OrderSide::Sell,
        status: SpotOrderStatus::Open,
        size: Decimal::ONE,
        orig_size: Decimal::ONE,
        sell_base_principal_frozen: Decimal::ONE,
        ..OrderBase::default()
    };
    check_cancel(arena, order, Coin::BTC, 6, |changes| {
        assert_release(changes, Coin::BTC, 1, 5);
    });
}

#[test]
fn partially_filled_buy_releases_only_unpaid_principal() {
    let arena = &common_entity::Bump::with_capacity(16384);
    let order = OrderBase {
        status: SpotOrderStatus::PartiallyFilled,
        size: Decimal::new(6, 1),
        buy_quote_principal_paid: Decimal::from(40),
        ..open_buy()
    };
    check_cancel(arena, order, Coin::USDT, 65, |changes| {
        assert_release(changes, Coin::USDT, 60, 5);
    });
}

#[test]
fn pending_emits_only_order_event() {
    let arena = &common_entity::Bump::with_capacity(16384);
    let order = OrderBase {
        status: SpotOrderStatus::Pending,
        buy_quote_principal_frozen: Decimal::ZERO,
        ..open_buy()
    };
    check_cancel(arena, order, Coin::USDT, 0, |changes| {
        assert!(changes.balance.is_none());
    });
}

#[test]
fn fully_released_buy_keeps_zero_frozen_balance() {
    let arena = &common_entity::Bump::with_capacity(16384);
    check_cancel(arena, open_buy(), Coin::USDT, 100, |changes| {
        assert_release(changes, Coin::USDT, 100, 0);
    });
}
