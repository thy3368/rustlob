use std::hint::black_box;
use std::panic::{AssertUnwindSafe, catch_unwind};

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
    let command = ReserveBalanceCommand {
        account_id: 7,
        amount: 40,
        lsn: 11,
        logical_ts: 12,
    };
    let state_given = ReserveBalanceStateGiven { available: 100 };

    let result = entity::assert_zero_alloc!({
        use_case.compute_state_changed(black_box(&command), black_box(&state_given))
    });
    let state_changed = match result {
        Ok(state_changed) => state_changed,
        Err(error) => panic!("预留余额应成功，实际错误: {error:?}"),
    };
    assert_eq!(state_changed.available, 60);

    let allocation_result = catch_unwind(AssertUnwindSafe(|| {
        entity::assert_zero_alloc!({
            let allocated = Box::new(black_box(42_u64));
            black_box(allocated);
        });
    }));

    alloc_guard::disable();
    assert!(
        allocation_result.is_err(),
        "Box 分配应触发 assert_zero_alloc! 断言失败"
    );
}
