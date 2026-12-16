//! cargo run --release -p entity --example alloc_guard_profile
//! 分位数按批次均摊。准备和回收在计时区外，计数包含准备和回收。
#![allow(
    clippy::print_stdout,
    clippy::disallowed_macros,
    clippy::indexing_slicing,
    clippy::cast_precision_loss,
    clippy::arithmetic_side_effects
)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::time::Instant;

use entity::harness::alloc_guard::{self, AllocationProbe as Probe, Guard, detailed_snapshot};

#[global_allocator]
static GLOBAL: Guard = Guard;
const BATCH: usize = 32;
const SAMPLES: usize = 100_000;
const SMALL: Layout = Layout::new::<[u64; 8]>();
const LARGE: Layout = Layout::new::<[u64; 16]>();

// 指针只在当前批次中存活，setup 和 cleanup 分别使用对应的原始和最终布局。
fn blocks(
    name: &str,
    allocator: &impl GlobalAlloc,
    before: Option<Layout>,
    after: Option<Layout>,
    zeroed: bool,
    tracking: bool,
    baseline: Option<[f64; 5]>,
) -> [f64; 5] {
    let mut ptrs = [std::ptr::null_mut(); BATCH];
    profile(name, tracking, baseline, || {
        if let Some(layout) = before {
            for p in &mut ptrs {
                // SAFETY: 两种布局均非零，空指针不会传给后续操作。
                *p = unsafe { allocator.alloc(layout) };
                assert!(!p.is_null());
            }
        }
        let start = Instant::now();
        for p in &mut ptrs {
            // SAFETY: 有输入时指针与布局来自本批次的成功分配。扩缩容对齐相同。
            // 无输出时在此释放，其他路径在判空后统一回收。
            unsafe {
                *p = black_box(match (before, after) {
                    (None, Some(l)) if zeroed => allocator.alloc_zeroed(l),
                    (None, Some(l)) => allocator.alloc(l),
                    (Some(l), Some(to)) => allocator.realloc(*p, l, to.size()),
                    (Some(l), None) => {
                        allocator.dealloc(*p, l);
                        std::ptr::null_mut()
                    }
                    (None, None) => unreachable!(),
                });
            }
        }
        let elapsed = start.elapsed().as_nanos();
        if let Some(layout) = after {
            for &p in &ptrs {
                assert!(!p.is_null());
                // SAFETY: 每个有效输出用最后一次分配对应的布局释放一次。
                unsafe { allocator.dealloc(p, layout) };
            }
        }
        elapsed
    })
}

fn profile(
    name: &str,
    tracking: bool,
    baseline: Option<[f64; 5]>,
    mut batch: impl FnMut() -> u128,
) -> [f64; 5] {
    let mut samples = vec![0_u128; SAMPLES];
    let mut medians = [0.; 5];
    let mut report = String::with_capacity(4096);
    if tracking {
        alloc_guard::enable();
    }
    for _ in 0..1000 {
        black_box(batch());
    }
    for (round, median) in medians.iter_mut().enumerate() {
        let before = detailed_snapshot();
        for sample in &mut samples {
            *sample = batch();
        }
        let stats = detailed_snapshot().delta(before);
        if tracking {
            alloc_guard::disable();
        }
        samples.sort_unstable();
        let ns = |i: usize| samples[i] as f64 / BATCH as f64;
        *median = ns(49_999);
        let rate = (SAMPLES * BATCH) as f64 * 1e9 / samples.iter().sum::<u128>() as f64;
        let extra = baseline.map(|b| *median - b[round]);
        use std::fmt::Write;
        let _ = writeln!(
            report,
            "{name} round={} p50_ns={:.3} p99_ns={:.3} p999_ns={:.3} ops_s={rate:.0} delta_system_ns={extra:?} batch_totals={stats:?}",
            round + 1,
            *median,
            ns(98_999),
            ns(99_899)
        );
        if tracking {
            alloc_guard::enable();
        }
    }
    if tracking {
        alloc_guard::disable();
    }
    print!("{report}");
    medians
}

fn probe_case<T>(name: &str, operation: impl Fn() -> T) {
    let (_, stats) = Probe::measure(|| {
        for _ in 0..BATCH {
            black_box(operation());
        }
    });
    assert!(stats.is_zero(), "{name} {stats:?}");
    println!(
        "{name} probe_heap_ops={} batch={BATCH}",
        stats.allocation_count() + stats.dealloc_count
    );
    profile(name, false, None, || {
        let start = Instant::now();
        for _ in 0..BATCH {
            black_box(operation());
        }
        start.elapsed().as_nanos()
    });
}

fn main() {
    Probe::assert_installed();
    println!("samples={SAMPLES} batch={BATCH} counts_include_setup_cleanup=true");
    for (name, from, to, zeroed) in [
        ("alloc", None, Some(SMALL), false),
        ("alloc_zeroed", None, Some(SMALL), true),
        ("grow", Some(SMALL), Some(LARGE), false),
        ("shrink", Some(LARGE), Some(SMALL), false),
        ("dealloc", Some(SMALL), None, false),
    ] {
        let base = blocks(
            &format!("system_{name}"),
            &System,
            from,
            to,
            zeroed,
            false,
            None,
        );
        blocks(
            &format!("off_{name}"),
            &GLOBAL,
            from,
            to,
            zeroed,
            false,
            Some(base),
        );
        blocks(
            &format!("on_{name}"),
            &GLOBAL,
            from,
            to,
            zeroed,
            true,
            Some(base),
        );
    }
    probe_case("snapshot", detailed_snapshot);
    probe_case("measure", || Probe::measure(|| black_box(())));
    probe_case("nested", || {
        Probe::measure(|| Probe::measure(|| black_box(())))
    });
    probe_case("macro", || entity::assert_zero_alloc!(black_box(())));
    probe_case("strict", || {
        entity::assert_zero_heap_activity!(black_box(()))
    });
}
