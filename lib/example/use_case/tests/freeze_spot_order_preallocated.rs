#![cfg(feature = "allocation-contract")]

use std::hint::black_box;
use std::sync::Mutex;

use bumpalo::Bump;
use common_entity::fsm_v2::Fsm;
use common_entity::harness::alloc_guard::{self, Guard};
use common_entity::{
    Entity, LogEntrySequencer, ReplayableDomainEvent, ReplayableEntityChanged, TrackDiff, UseCaseV3,
};
use example_core_entity::account::coin::Coin;
use example_core_entity::account::symbol::Symbol;
use example_core_entity::entity::common::PriceType;
use example_core_entity::entity::common::common_order::OrderBase;
use example_core_entity::{
    BalanceV2, BalanceV2Command, OrderSide, OrderTif, PartyId, SpotOrderStatus, SpotOrderV7,
};
use example_core_use_case::{
    Freeze4SpotOrderV2UseCase, FreezeSpotOrderV2AfterChanges, FreezeSpotOrderV2Cmd,
    FreezeSpotOrderV2Error, FreezeSpotOrderV2State,
};
use rust_decimal::Decimal;

#[global_allocator]
static GLOBAL: Guard = Guard;
static TEST_LOCK: Mutex<()> = Mutex::new(());

fn fixture() -> (
    Freeze4SpotOrderV2UseCase,
    common_entity::LogEntry<FreezeSpotOrderV2Cmd>,
    FreezeSpotOrderV2State,
) {
    let owner = PartyId::new("alice").expect("valid static party id");
    let order = SpotOrderV7::from_record(OrderBase {
        owner: owner.clone(),
        order_id: 42,
        symbol: Symbol::new(1, Coin::BTC, Coin::USDT),
        side: OrderSide::Buy,
        limit_px: Decimal::from(100),
        size: Decimal::ONE,
        orig_size: Decimal::ONE,
        execution: PriceType::Limit,
        tif: OrderTif::Gtc,
        status: SpotOrderStatus::Pending,
        lsn: 10,
        ..OrderBase::default()
    })
    .expect("测试订单应有效");
    let balance = BalanceV2::new(owner, 7, u64::from(Coin::USDT.index()), 150, 0, 10, 1);
    let state = FreezeSpotOrderV2State { order, balance };
    let command = LogEntrySequencer::from_metadata_with_topic(
        3,
        4,
        11,
        12,
        13,
        "alice".to_owned(),
        FreezeSpotOrderV2Cmd { order_id: 42 },
    );
    (Freeze4SpotOrderV2UseCase, command, state)
}

fn prepared_state_changed(state: &FreezeSpotOrderV2State) -> FreezeSpotOrderV2AfterChanges {
    let mut event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
    event.field_changes.reserve(BalanceV2::MAX_FIELD_CHANGES);
    FreezeSpotOrderV2AfterChanges {
        balance_after: state.balance.clone(),
        event,
    }
}

fn expected_state_changed(
    command: &common_entity::LogEntry<FreezeSpotOrderV2Cmd>,
    state: &FreezeSpotOrderV2State,
) -> FreezeSpotOrderV2AfterChanges {
    let requirement = state
        .order
        .taker_freeze_amount()
        .expect("测试订单应有冻结要求");
    let mut balance_after = state.balance.clone();
    let mut event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
    event.field_changes.reserve(BalanceV2::MAX_FIELD_CHANGES);
    let balance_command = LogEntrySequencer::from_metadata_with_topic(
        0,
        state.balance.partition(),
        command.lsn(),
        command.logical_ts(),
        0,
        String::new(),
        BalanceV2Command::Freeze {
            amount: requirement.amount(),
        },
    );
    state
        .balance
        .transition_into(balance_command, &mut balance_after, &mut event)
        .expect("标准 FSM freeze 应成功");
    FreezeSpotOrderV2AfterChanges {
        balance_after,
        event,
    }
}

#[test]
fn in_place_freeze_matches_standard_fsm_balance_and_replay_event() {
    let _guard = TEST_LOCK.lock().expect("测试锁不应中毒");
    // Rule: 原地接口只改变结果所有权，不改变余额或 replay event 语义。
    // Given: Alice 用 150 USDT 可用余额挂出需要冻结 100 USDT 的买单。
    let (use_case, command, state) = fixture();
    let expected = expected_state_changed(&command, &state);
    let mut actual = prepared_state_changed(&state);

    // When: use case 将冻结结果写入调用方准备的 StateChanged。
    use_case
        .compute_state_changed(&command, &state, &mut actual)
        .expect("原地 freeze 应成功");

    // Then: 余额和 replay event 与标准 FSM 路径完全一致。
    assert_eq!(actual.balance_after, expected.balance_after);
    assert_eq!(actual.balance_after.available(), Decimal::from(50));
    assert_eq!(actual.balance_after.frozen(), Decimal::from(100));
    assert_eq!(actual.replayable_events(), expected.replayable_events());
}

#[test]
fn compute_into_uses_no_global_or_bump_allocations() {
    let _guard = TEST_LOCK.lock().expect("测试锁不应中毒");
    // Rule: 只计量 compute_state_changed_only_into 时不得发生全局或 Bump 分配。
    // Given: StateChanged 及其空 replay event 占位缓冲已在计量窗口外准备完成。
    let (use_case, command, state) = fixture();
    use_case.check_command(&command).expect("command 应有效");
    use_case
        .validate_state_given(&command, &state)
        .expect("state 应有效");
    let arena = Bump::new();
    let state_changed = arena.alloc(prepared_state_changed(&state));
    let allocated_bytes = arena.allocated_bytes();

    // When: 只执行原地计算阶段。
    alloc_guard::enable();
    let result = common_entity::assert_zero_alloc!({
        use_case.compute_state_changed_only_into(
            black_box(&command),
            black_box(&state),
            black_box(state_changed),
        )
    });
    alloc_guard::disable();

    // Then: 计算成功，arena 没有扩容，真实事件保留在 after truth 中。
    result.expect("原地 freeze 应成功");
    assert_eq!(arena.allocated_bytes(), allocated_bytes);
    assert_eq!(state_changed.replayable_events().len(), 1);
}

#[test]
fn compute_into_reuses_the_same_preallocated_state_changed() {
    let _guard = TEST_LOCK.lock().expect("测试锁不应中毒");
    // Rule: StateChanged 中的空 replay event 占位缓冲只能消费一次。
    // Given: 第一次原地计算已经把占位事件替换为真实事件。
    let (use_case, command, state) = fixture();
    let mut state_changed = prepared_state_changed(&state);
    use_case
        .compute_state_changed_only_into(&command, &state, &mut state_changed)
        .expect("第一次计算应成功");

    // When/Then: 第二次使用同一目标重置并覆盖事件，仍然成功。
    use_case
        .compute_state_changed_only_into(&command, &state, &mut state_changed)
        .expect("重复计算应复用同一事件缓冲");
    assert_eq!(state_changed.replayable_events().len(), 1);
}
