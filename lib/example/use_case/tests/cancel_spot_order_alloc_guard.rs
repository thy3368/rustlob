#![cfg(feature = "allocation-contract")]

use std::hint::black_box;
use std::sync::Mutex;

use common_entity::harness::alloc_guard::{self, Guard};
use common_entity::{
    LogEntry, LogEntrySequencer, ReplayableDomainEvent, ReplayableEntityChanged, TrackDiff,
    UpdatedEntityEvents, UseCaseV3,
};
use example_core_entity::account::coin::Coin;
use example_core_entity::account::symbol::Symbol;
use example_core_entity::common::identifiers::OrderId;
use example_core_entity::entity::common::PriceType;
use example_core_entity::entity::common::common_order::OrderBase;
use example_core_entity::{
    BalanceV2, Cloid, OrderSide, OrderTif, PartyId, SpotOrderStatus, SpotOrderV7,
};
use example_core_use_case::{
    CancelSpotOrderFsmV3Changes, CancelSpotOrderFsmV3Cmd, CancelSpotOrderFsmV3State,
    CancelSpotOrderFsmV3UseCase,
};
use rust_decimal::Decimal;

#[global_allocator]
static GLOBAL: Guard = Guard;
static TEST_LOCK: Mutex<()> = Mutex::new(());

fn fixture(
    status: SpotOrderStatus,
    cloid: Option<&str>,
) -> (
    CancelSpotOrderFsmV3UseCase,
    LogEntry<CancelSpotOrderFsmV3Cmd>,
    CancelSpotOrderFsmV3State,
) {
    let owner = PartyId::new("alice").expect("valid static party id");
    let frozen = if status == SpotOrderStatus::Pending {
        Decimal::ZERO
    } else {
        Decimal::from(100)
    };
    let order = SpotOrderV7::from_record(OrderBase {
        owner: owner.clone(),
        order_id: 42,
        cloid: cloid.map(|value| Cloid::parse(value).unwrap()),
        symbol: Symbol::new(1, Coin::BTC, Coin::USDT),
        side: OrderSide::Buy,
        limit_px: Decimal::from(100),
        size: Decimal::ONE,
        orig_size: Decimal::ONE,
        execution: PriceType::Limit,
        tif: OrderTif::Gtc,
        status,
        buy_quote_principal_frozen: frozen,
        lsn: 10,
        ..OrderBase::default()
    })
    .expect("测试订单应有效");
    let balance = BalanceV2::new(owner, 7, u64::from(Coin::USDT.index()), 0, frozen, 10, 1);
    let state = CancelSpotOrderFsmV3State { order, balance };
    let order_id = cloid.map_or(OrderId::Oid(42), |value| OrderId::cloid(value).unwrap());
    let command = LogEntrySequencer::from_metadata_with_topic(
        3,
        4,
        11,
        12,
        13,
        "alice".to_owned(),
        CancelSpotOrderFsmV3Cmd { order_id },
    );
    (CancelSpotOrderFsmV3UseCase, command, state)
}

fn prepared_state_changed(state: &CancelSpotOrderFsmV3State) -> CancelSpotOrderFsmV3Changes {
    let mut order_event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
    order_event
        .field_changes
        .reserve(SpotOrderV7::MAX_FIELD_CHANGES);
    let mut balance_event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
    balance_event
        .field_changes
        .reserve(BalanceV2::MAX_FIELD_CHANGES);
    CancelSpotOrderFsmV3Changes {
        order: UpdatedEntityEvents::from_event_slots(state.order.clone(), vec![order_event]),
        balance: Some(UpdatedEntityEvents::from_event_slots(
            state.balance.clone(),
            vec![balance_event],
        )),
    }
}

#[test]
fn open_buy_cancel_is_zero_alloc_and_preserves_order_balance_and_event_semantics() {
    let _guard = TEST_LOCK.lock().expect("测试锁不应中毒");
    // Rule: 调用方预备目标后，完整取消计算不得发生全局堆分配。
    // Given: Alice 有一张已冻结 100 USDT 本金的 BTC/USDT 开放买单及对应余额。
    let (use_case, command, state) = fixture(SpotOrderStatus::Open, None);
    let mut changed = prepared_state_changed(&state);

    // When: 只计量完整 compute_state_changed。
    alloc_guard::enable();
    let result = common_entity::assert_zero_alloc!(use_case.compute_state_changed(
        black_box(&command),
        black_box(&state),
        black_box(&mut changed),
    ));
    alloc_guard::disable();

    // Then: 订单取消，冻结资金全部释放，事件顺序和元数据保持稳定。
    result.expect("匹配 owner 的开放订单应取消成功");
    assert_eq!(changed.order.after().status(), SpotOrderStatus::Canceled);
    let balance = changed.balance.as_ref().expect("开放买单应释放冻结余额");
    assert_eq!(balance.after().available(), Decimal::from(100));
    assert_eq!(balance.after().frozen(), Decimal::ZERO);
    let events = changed.replayable_events();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].command_index, 0);
    assert_eq!(events[1].command_index, 1);
    assert!(events.iter().all(|event| event.lsn == command.lsn()));
    assert!(
        events
            .iter()
            .all(|event| event.logical_ts == command.logical_ts())
    );
}

#[test]
fn pending_cancel_is_zero_alloc_and_emits_only_the_order_event() {
    let _guard = TEST_LOCK.lock().expect("测试锁不应中毒");
    // Rule: 未冻结资金的 Pending 订单取消时，不应制造余额变化。
    // Given: Alice 有一张尚未冻结的 Pending 买单。
    let (use_case, command, state) = fixture(SpotOrderStatus::Pending, None);
    let mut changed = prepared_state_changed(&state);

    // When: 原地计算取消结果。
    alloc_guard::enable();
    let result = common_entity::assert_zero_alloc!(use_case.compute_state_changed(
        black_box(&command),
        black_box(&state),
        black_box(&mut changed),
    ));
    alloc_guard::disable();

    // Then: 仅订单变为 Canceled，余额不变且只有一个订单事件。
    result.expect("Pending 订单应取消成功");
    assert_eq!(changed.order.after().status(), SpotOrderStatus::Canceled);
    assert!(changed.balance.is_none());
    let events = changed.replayable_events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].command_index, 0);
}

#[test]
fn cancel_by_cloid_reuses_preallocated_string_capacity() {
    let _guard = TEST_LOCK.lock().expect("测试锁不应中毒");
    // Rule: 带 cloid 的订单取消必须复用预备实体中的字符串容量。
    // Given: 订单和 command 使用同一个较长 cloid。
    let cloid = "alice-client-order-id-0000000000000042";
    let (use_case, command, state) = fixture(SpotOrderStatus::Open, Some(cloid));
    let mut changed = prepared_state_changed(&state);

    // When: 在分配守卫内按 cloid 取消。
    alloc_guard::enable();
    let result = common_entity::assert_zero_alloc!(use_case.compute_state_changed(
        black_box(&command),
        black_box(&state),
        black_box(&mut changed),
    ));
    alloc_guard::disable();

    // Then: 取消成功，cloid 内容保持不变。
    result.expect("cloid 匹配的订单应取消成功");
    assert_eq!(
        changed.order.after().order_base().cloid.as_deref(),
        Some(cloid)
    );
}

#[test]
fn compute_into_resets_and_reuses_state_changed_buffers() {
    let _guard = TEST_LOCK.lock().expect("测试锁不应中毒");
    // Rule: 每次完整计算先重置 active events，并复用预分配 slots。
    // Given: 第一次原地取消已经使用目标缓冲。
    let (use_case, command, state) = fixture(SpotOrderStatus::Open, None);
    let mut changed = prepared_state_changed(&state);
    use_case
        .compute_state_changed(&command, &state, &mut changed)
        .expect("第一次取消应成功");

    let first_events = changed.replayable_events().len();

    // When: 第二次使用同一目标执行相同的完整计算。
    use_case
        .compute_state_changed(&command, &state, &mut changed)
        .expect("重复完整计算应复用预分配缓冲");

    // Then: active events 被替换而不是追加，最终业务状态保持一致。
    assert_eq!(changed.replayable_events().len(), first_events);
    assert_eq!(changed.order.after().status(), SpotOrderStatus::Canceled);
    assert_eq!(
        changed
            .balance
            .as_ref()
            .map(|balance| balance.after().frozen()),
        Some(Decimal::ZERO)
    );
}
