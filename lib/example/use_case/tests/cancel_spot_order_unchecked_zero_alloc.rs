#![cfg(feature = "allocation-contract")]

use common_entity::harness::alloc_guard::Guard;
use common_entity::{
    EntityEventV7, LogEntrySequencer, ReplayableDomainEventV7, UpdatedEntityEvents, UseCaseV3Kernel,
};
use example_core_entity::account::coin::Coin;
use example_core_entity::account::symbol::Symbol;
use example_core_entity::common::identifiers::OrderId;
use example_core_entity::entity::common::PriceType;
use example_core_entity::entity::common::common_order::OrderBase;
use example_core_entity::{BalanceV2, OrderSide, OrderTif, PartyId, SpotOrderStatus, SpotOrderV7};
use example_core_use_case::{
    CancelSpotOrderFsmV3Changes, CancelSpotOrderFsmV3Cmd, CancelSpotOrderFsmV3Error,
    CancelSpotOrderFsmV3State, CancelSpotOrderFsmV3UseCase,
};
use rust_decimal::Decimal;

#[global_allocator]
static GLOBAL: Guard = Guard;

#[test]
fn allocation_guard_is_installed() {
    common_entity::harness::alloc_guard::AllocationProbe::assert_installed();
}

fn slot(
    arena: &common_entity::Bump,
    capacity: u16,
) -> ReplayableDomainEventV7<&common_entity::Bump> {
    ReplayableDomainEventV7::slot(arena, capacity)
}

fn check_cancel<'a>(
    arena: &'a common_entity::Bump,
    order: OrderBase,
    coin: Coin,
    frozen: u64,
    with_buffer: bool,
    verify: impl FnOnce(Result<(), CancelSpotOrderFsmV3Error>, &CancelSpotOrderFsmV3Changes),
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
    let mut changes = CancelSpotOrderFsmV3Changes {
        order: UpdatedEntityEvents::from_event_slots(
            state.order.clone(),
            [slot(arena, SpotOrderV7::FIELD_COUNT)],
        ),
        balance: with_buffer.then(|| {
            UpdatedEntityEvents::from_event_slots(
                state.balance.clone(),
                [slot(arena, BalanceV2::FIELD_COUNT)],
            )
        }),
    };

    let result = common_entity::assert_zero_heap_activity!({
        CancelSpotOrderFsmV3UseCase.compute_state_changed_only_into_unchecked(
            arena,
            &cmd,
            &state,
            &mut changes,
        )
    });
    if result.is_ok() {
        assert_eq!(changes.order.after().status(), SpotOrderStatus::Canceled);
        let [event] = changes.order.events() else {
            panic!("应产生一个订单事件")
        };
        assert_eq!(event.command_index, 0);
        assert_eq!(event.lsn, cmd.lsn());
        assert!(!event.metadata().is_empty());
    }
    verify(result, &changes);
}

fn assert_release(changes: &CancelSpotOrderFsmV3Changes, coin: Coin, amount: u64) {
    let balance = changes.balance.as_ref().unwrap();
    assert_eq!(balance.after().coin_idx(), u64::from(coin.index()));
    assert_eq!(balance.after().available(), Decimal::from(amount));
    // 账户中另有 5 单位冻结资金，撤单不能动用。
    assert_eq!(balance.after().frozen(), Decimal::from(5));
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
    let arena = &common_entity::Bump::new();
    check_cancel(
        arena,
        open_buy(),
        Coin::USDT,
        105,
        true,
        |result, changes| {
            result.unwrap();
            assert_release(changes, Coin::USDT, 100);
        },
    );
}

#[test]
fn open_sell_releases_base() {
    let arena = &common_entity::Bump::new();
    let order = OrderBase {
        side: OrderSide::Sell,
        status: SpotOrderStatus::Open,
        size: Decimal::ONE,
        orig_size: Decimal::ONE,
        sell_base_principal_frozen: Decimal::ONE,
        ..OrderBase::default()
    };
    check_cancel(arena, order, Coin::BTC, 6, true, |result, changes| {
        result.unwrap();
        assert_release(changes, Coin::BTC, 1);
    });
}

#[test]
fn partially_filled_buy_releases_only_unpaid_principal() {
    let arena = &common_entity::Bump::new();
    let order = OrderBase {
        status: SpotOrderStatus::PartiallyFilled,
        size: Decimal::new(6, 1),
        buy_quote_principal_paid: Decimal::from(40),
        ..open_buy()
    };
    check_cancel(arena, order, Coin::USDT, 65, true, |result, changes| {
        result.unwrap();
        assert_release(changes, Coin::USDT, 60);
    });
}

#[test]
fn pending_emits_only_order_event() {
    let arena = &common_entity::Bump::new();
    let order = OrderBase {
        status: SpotOrderStatus::Pending,
        buy_quote_principal_frozen: Decimal::ZERO,
        ..open_buy()
    };
    check_cancel(arena, order, Coin::USDT, 0, true, |result, changes| {
        result.unwrap();
        assert!(changes.balance.is_none());
    });
}

#[test]
fn missing_balance_buffer_rejects_before_order_transition() {
    let arena = &common_entity::Bump::new();
    check_cancel(
        arena,
        open_buy(),
        Coin::USDT,
        105,
        false,
        |result, changes| {
            assert_eq!(
                result,
                Err(CancelSpotOrderFsmV3Error::ReplayEventBufferUnavailable)
            );
            assert!(changes.order.events().is_empty());
            assert_eq!(changes.order.after().status(), SpotOrderStatus::Open);
            assert!(changes.balance.is_none());
        },
    );
}
