#![cfg(feature = "allocation-contract")]

use std::alloc::{GlobalAlloc, Layout};
use std::cell::Cell;

use common_entity::harness::alloc_guard::{self, Guard};
use common_entity::{
    LogEntrySequencer, ReplayableDomainEvent, TrackDiff, UpdatedEntityEvents, UseCaseV3Kernel,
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

// Guard 统计分配和重分配，另在同一线程、同一计量区间统计释放。
thread_local! {
    static DEALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

struct TestAllocator;

#[global_allocator]
static GLOBAL: TestAllocator = TestAllocator;

// SAFETY: 所有操作均将原始参数转交同一个 Guard，计数不改变内存所有权。
unsafe impl GlobalAlloc for TestAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: 调用方保证布局有效。
        unsafe { Guard.alloc(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: 原指针、布局和新大小满足调用方的重分配契约。
        unsafe { Guard.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if alloc_guard::is_enabled() {
            DEALLOCATIONS.set(DEALLOCATIONS.get().saturating_add(1));
        }
        // SAFETY: 指针和布局对应此前由 Guard 分配的内存。
        unsafe { Guard.dealloc(ptr, layout) }
    }
}

fn slot(capacity: usize) -> ReplayableDomainEvent {
    let mut event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
    event.field_changes.reserve(capacity);
    event
}

fn check_cancel(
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
            vec![slot(SpotOrderV7::MAX_FIELD_CHANGES)],
        ),
        balance: with_buffer.then(|| {
            UpdatedEntityEvents::from_event_slots(
                state.balance.clone(),
                vec![slot(BalanceV2::MAX_FIELD_CHANGES)],
            )
        }),
    };

    DEALLOCATIONS.set(0);
    let result = common_entity::assert_zero_alloc!({
        alloc_guard::enable();
        let result = CancelSpotOrderFsmV3UseCase.compute_state_changed_only_into_unchecked(
            &cmd,
            &state,
            &mut changes,
        );
        alloc_guard::disable();
        result
    });
    let frees = DEALLOCATIONS.get();
    if result.is_ok() {
        assert_eq!(changes.order.after().status(), SpotOrderStatus::Canceled);
        let [event] = changes.order.events() else {
            panic!("应产生一个订单事件")
        };
        assert_eq!(event.command_index, 0);
        assert_eq!(event.lsn, cmd.lsn());
        assert!(!event.field_changes.is_empty());
    }
    verify(result, &changes);
    assert_eq!(frees, 0, "撤单计算期间发生堆释放");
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
    assert!(!event.field_changes.is_empty());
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
    check_cancel(open_buy(), Coin::USDT, 105, true, |result, changes| {
        result.unwrap();
        assert_release(changes, Coin::USDT, 100);
    });
}

#[test]
fn open_sell_releases_base() {
    let order = OrderBase {
        side: OrderSide::Sell,
        status: SpotOrderStatus::Open,
        size: Decimal::ONE,
        orig_size: Decimal::ONE,
        sell_base_principal_frozen: Decimal::ONE,
        ..OrderBase::default()
    };
    check_cancel(order, Coin::BTC, 6, true, |result, changes| {
        result.unwrap();
        assert_release(changes, Coin::BTC, 1);
    });
}

#[test]
fn partially_filled_buy_releases_only_unpaid_principal() {
    let order = OrderBase {
        status: SpotOrderStatus::PartiallyFilled,
        size: Decimal::new(6, 1),
        buy_quote_principal_paid: Decimal::from(40),
        ..open_buy()
    };
    check_cancel(order, Coin::USDT, 65, true, |result, changes| {
        result.unwrap();
        assert_release(changes, Coin::USDT, 60);
    });
}

#[test]
fn pending_emits_only_order_event() {
    let order = OrderBase {
        status: SpotOrderStatus::Pending,
        buy_quote_principal_frozen: Decimal::ZERO,
        ..open_buy()
    };
    check_cancel(order, Coin::USDT, 0, true, |result, changes| {
        result.unwrap();
        assert!(changes.balance.is_none());
    });
}

#[test]
fn missing_balance_buffer_rejects_before_order_transition() {
    check_cancel(open_buy(), Coin::USDT, 105, false, |result, changes| {
        assert_eq!(
            result,
            Err(CancelSpotOrderFsmV3Error::ReplayEventBufferUnavailable)
        );
        assert!(changes.order.events().is_empty());
        assert_eq!(changes.order.after().status(), SpotOrderStatus::Open);
        assert!(changes.balance.is_none());
    });
}
