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
fn zero_allocation_assertion_preserves_results_and_detects_allocations()
-> Result<(), Box<dyn std::error::Error>> {
    alloc_guard::enable();

    let use_case = ReserveBalanceUseCase;
    let command = entity::LogEntrySequencer::from_metadata_with_topic(
        0,
        7,
        11,
        12,
        0,
        entity::PartyId::new("account-7")?,
        ReserveBalanceCommand {
            account_id: 7,
            amount: 40,
        },
    );
    let arena = &entity::Bump::new();
    let arena = &entity::Bump::new();
    let state_given = ReserveBalanceStateGiven { available: 100 };
    let mut state_changed =
        support::reserve_balance_use_case::ReserveBalanceStateChanged { available: 0 };

    let result = entity::assert_zero_alloc!({
        use_case.compute_state_changed(
            arena,
            black_box(&command),
            black_box(&state_given),
            black_box(&mut state_changed),
        )
    });
    assert!(result.is_ok(), "预留余额应成功 {result:?}");
    assert_eq!(state_changed.available, 60);
    alloc_guard::disable();
    Ok(())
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
    assert!(catch_unwind(|| entity::assert_zero_alloc!(allocate())).is_err());
    assert!(!alloc_guard::is_enabled());
}

#[test]
fn nested_macro_keeps_outer_activity() {
    alloc_guard::enable();
    let result = catch_unwind(|| {
        entity::assert_zero_alloc!({
            allocate();
            entity::assert_zero_alloc!(black_box(1))
        })
    });
    alloc_guard::disable();
    assert!(result.is_err());
}

// 专门验证 unwind 期间的 TLS 恢复，捕获只发生在测试边界。
#[allow(clippy::disallowed_methods)]
fn catch_unwind<T>(f: impl FnOnce() -> T + std::panic::UnwindSafe) -> std::thread::Result<T> {
    std::panic::catch_unwind(f)
}

use alloc_guard::{
    AllocationProbe as Probe, AllocationStats as Stats, AllocationViolation as Violation,
};

#[test]
fn nested_deltas_preserve_history_and_business_error() {
    alloc_guard::enable();
    allocate();
    let before = alloc_guard::detailed_snapshot();
    let mut calls = 0;
    let ((err, middle), outer) = Probe::measure(|| {
        allocate();
        Probe::measure(|| {
            allocate();
            let (result, inner) = Probe::measure(|| {
                calls += 1;
                allocate();
                Err::<(), _>(42)
            });
            assert_eq!(inner.alloc_count, 1);
            result
        })
    });
    alloc_guard::disable();
    assert_eq!(calls, 1);
    assert_eq!(err, Err(42));
    assert_eq!(middle.alloc_count, 2);
    assert_eq!(outer.alloc_count, 3);
    assert_eq!(alloc_guard::detailed_snapshot().delta(before), outer);
    assert_eq!(outer.dealloc_count, 3);
    assert_eq!(outer.allocation_bytes(), 24);
}

#[test]
fn restores_depth_on_unwind_and_rejects_reset() {
    alloc_guard::disable();
    alloc_guard::enable();
    alloc_guard::enable();
    let panic = catch_unwind(|| {
        Probe::measure(|| {
            entity::assert_zero_heap_activity!({
                allocate();
                alloc_guard::enable();
                if black_box(true) {
                    std::panic::panic_any(37_u32)
                }
            })
        })
    })
    .unwrap_err();
    assert_eq!(panic.downcast_ref::<u32>(), Some(&37));
    alloc_guard::disable();
    assert!(alloc_guard::is_enabled());
    alloc_guard::disable();
    assert!(!alloc_guard::is_enabled());
    assert!(catch_unwind(|| Probe::measure(alloc_guard::reset)).is_err());
    assert!(!alloc_guard::is_enabled());
    alloc_guard::reset();
    let (_, stats) = Probe::measure(|| {
        alloc_guard::disable();
        allocate();
    });
    assert_eq!(stats.alloc_count, 1);
}

#[test]
fn checks_early_exits() {
    fn early() -> u8 {
        entity::assert_zero_alloc!({
            allocate();
            if black_box(true) {
                return 3;
            }
            4
        })
    }
    fn propagate() -> Result<(), u8> {
        entity::assert_zero_heap_activity!({
            allocate();
            Err(2)?;
            Ok(())
        })
    }
    assert!(catch_unwind(early).is_err());
    assert!(catch_unwind(propagate).is_err());
    assert!(
        catch_unwind(|| {
            for _ in 0..2 {
                entity::assert_zero_alloc!({
                    allocate();
                    if black_box(true) {
                        break;
                    }
                });
            }
        })
        .is_err()
    );
    assert!(!alloc_guard::is_enabled());
}

#[test]
fn release_only_and_empty_measurements() {
    let a = black_box(Box::new(7));
    let b = black_box(Box::new(8));
    entity::assert_zero_alloc!(drop(a));
    assert!(catch_unwind(|| entity::assert_zero_heap_activity!(drop(b))).is_err());
    let ((_, inner), outer) =
        Probe::measure(|| Probe::measure(|| entity::assert_zero_heap_activity!(black_box(1))));
    assert!(inner.is_zero() && outer.is_zero());
}

#[test]
fn independent_threads() {
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        let run = |n| {
            barrier.wait();
            Probe::measure(|| {
                for _ in 0..n {
                    allocate();
                }
            })
            .1
            .alloc_count
        };
        let a = scope.spawn(move || run(2));
        assert_eq!(run(5), 5);
        assert!(matches!(a.join(), Ok(2)));
    });
}

#[test]
fn allocator_boundaries() -> Result<(), std::alloc::LayoutError> {
    use std::alloc::{GlobalAlloc, Layout};
    for align in [1, 8, 128] {
        let mut layout = Layout::from_size_align(32, align)?;
        // SAFETY: 使用非零合法布局，先判空再读取已清零的区域。
        let (mut ptr, alloc) = Probe::measure(|| unsafe { Guard.alloc_zeroed(layout) });
        assert!(!ptr.is_null());
        // SAFETY: 分配成功，整个布局已初始化，读取在重分配前结束。
        assert_eq!(unsafe { std::slice::from_raw_parts(ptr, 32) }, &[0; 32]);
        assert_eq!(
            alloc,
            Stats {
                alloc_count: 1,
                alloc_bytes: 32,
                ..Stats::default()
            }
        );
        assert_eq!(
            alloc.check_zero_allocations(),
            Err(Violation::Allocations(alloc))
        );
        assert!(alloc.check_zero_reallocations().is_ok());
        for (size, growth) in [(96, 64), (16, 0), (16, 0)] {
            // SAFETY: 始终传入最近成功分配的指针和布局，新布局非零且对齐不变。
            let (next, s) = Probe::measure(|| unsafe { Guard.realloc(ptr, layout, size) });
            assert!(!next.is_null());
            ptr = next;
            layout = Layout::from_size_align(size, align)?;
            assert_eq!(
                s,
                Stats {
                    realloc_count: 1,
                    realloc_bytes: growth,
                    ..Stats::default()
                }
            );
            assert_eq!(
                s.check_zero_reallocations(),
                Err(Violation::Reallocations(s))
            );
        }
        // SAFETY: 用最后一次成功重分配的布局释放一次。
        let (_, free) = Probe::measure(|| unsafe { Guard.dealloc(ptr, layout) });
        assert_eq!(
            free,
            Stats {
                dealloc_count: 1,
                dealloc_bytes: 16,
                ..Stats::default()
            }
        );
        assert_eq!(
            free.check_zero_deallocations(),
            Err(Violation::Deallocations(free))
        );
        assert_eq!(
            free.check_zero_heap_activity(),
            Err(Violation::HeapActivity(free))
        );
    }
    Ok(())
}

#[test]
fn counters_fail_closed() {
    let zero = Stats::default();
    for field in [
        (|s: &mut Stats| &mut s.alloc_count) as fn(&mut Stats) -> &mut u64,
        |s| &mut s.alloc_bytes,
        |s| &mut s.realloc_count,
        |s| &mut s.realloc_bytes,
        |s| &mut s.dealloc_count,
        |s| &mut s.dealloc_bytes,
    ] {
        let mut after = zero;
        *field(&mut after) = 1;
        assert_eq!(after.delta(zero), after);
        assert!(after.delta(after).is_zero());
        assert!(catch_unwind(|| zero.delta(after)).is_err());
        *field(&mut after) = u64::MAX;
        assert!(after.delta(after).check_zero_heap_activity().is_err());
    }
    alloc_guard::reset();
    for before in [(1, 0), (0, 1)] {
        assert!(catch_unwind(|| alloc_guard::assert_unchanged("rollback", Some(before))).is_err());
    }
}
