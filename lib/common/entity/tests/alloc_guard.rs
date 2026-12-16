use std::hint::black_box;

use entity::UseCaseV3;
use entity::harness::alloc_guard::{self, Guard};
use support::reserve_balance_use_case::{
    ReserveBalanceCommand, ReserveBalanceStateGiven, ReserveBalanceUseCase,
};

mod support;

#[global_allocator]
static GLOBAL: Guard = Guard;

#[test]
fn zero_allocation_assertion_preserves_results_and_detects_allocations() {
    alloc_guard::enable();

    let use_case = ReserveBalanceUseCase;
    let command = entity::LogEntrySequencer::from_metadata_with_topic(
        0,
        7,
        11,
        12,
        0,
        entity::PartyId::new("account-7").unwrap(),
        ReserveBalanceCommand {
            account_id: 7,
            amount: 40,
        },
    );
    let state_given = ReserveBalanceStateGiven { available: 100 };
    let mut state_changed =
        support::reserve_balance_use_case::ReserveBalanceStateChanged { available: 0 };

    let result = entity::assert_zero_alloc!({
        use_case.compute_state_changed(
            black_box(&command),
            black_box(&state_given),
            black_box(&mut state_changed),
        )
    });
    match result {
        Ok(()) => {}
        Err(error) => panic!("预留余额应成功，实际错误: {error:?}"),
    }
    assert_eq!(state_changed.available, 60);
    alloc_guard::disable();
}

#[test]
fn nested_guard_tracks_growth_and_release() {
    use entity::harness::alloc_guard::AllocationStats;

    alloc_guard::reset();
    alloc_guard::enable();
    let mut bytes = Vec::<u8>::with_capacity(black_box(32));
    alloc_guard::enable();
    bytes.reserve_exact(black_box(96));
    alloc_guard::disable();
    drop(black_box(bytes));
    alloc_guard::disable();
    assert_eq!(alloc_guard::snapshot_if_enabled(), None);
    assert_eq!(alloc_guard::snapshot(), (2, 96));
    assert_eq!(
        alloc_guard::detailed_snapshot(),
        AllocationStats {
            alloc_count: 1,
            alloc_bytes: 32,
            realloc_count: 1,
            realloc_bytes: 64,
            dealloc_count: 1,
            dealloc_bytes: 96,
        }
    );
    alloc_guard::reset();
    assert_eq!(alloc_guard::detailed_snapshot(), AllocationStats::default());
}

fn allocate() {
    drop(black_box(Box::new(black_box(17_u64))));
}

#[test]
fn macro_enables_tracking() {
    assert!(std::panic::catch_unwind(|| entity::assert_zero_alloc!({allocate()})).is_err());
    assert!(!alloc_guard::is_enabled());
}

#[test]
fn nested_macro_keeps_outer_activity() {
    alloc_guard::enable();
    let result = std::panic::catch_unwind(|| entity::assert_zero_alloc!({
        allocate();
        entity::assert_zero_alloc!({black_box(1)})
    }));
    alloc_guard::disable();
    assert!(result.is_err());
}
