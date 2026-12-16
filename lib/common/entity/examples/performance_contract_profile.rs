use std::convert::Infallible;
use std::hint::black_box;

use entity::harness::alloc_guard::{self, AllocationProbe};
use entity::harness::arena_guard::ArenaProbe;
use entity::harness::contention_guard::ContentionProbe;
use entity::harness::copy_guard::CopyProbe;
use entity::harness::latency_guard::{LatencyConfig, LatencyProbe};
use entity::harness::work_guard::WorkProbe;

#[global_allocator]
static ALLOCATOR: alloc_guard::Guard = alloc_guard::Guard;

#[inline(never)]
fn operation(value: u64) -> u64 {
    #[cfg(feature = "work-contract")]
    WorkProbe::record_iteration();
    value.wrapping_mul(3)
}

fn run(mut run: impl FnMut() -> u64) {
    for batch_size in [1, 32, 128] {
        let mut probe = LatencyProbe::new(LatencyConfig {
            batch_size,
            ..LatencyConfig::default()
        })
        .unwrap();
        let report = probe.run(|| Ok::<_, Infallible>(black_box(run()))).unwrap();
        for (round, stats) in report.rounds.iter().enumerate() {
            println!(
                "{}",
                serde_json::json!({
                    "round": round, "batch_size": batch_size, "samples": stats.samples,
                    "p50_batch_ns": stats.p50_ns, "p99_batch_ns": stats.p99_ns, "p999_batch_ns": stats.p999_ns,
                    "max_batch_ns": stats.max_ns, "operations_per_second": stats.operations_per_second,
                    "timer_cost_ns": report.timer_cost_ns, "cold_ns": report.cold_ns,
                })
            );
        }
        println!(
            "批量 {batch_size} 的 P99 中位数为 {:?} ns",
            report.median_u64(|s| s.p99_ns)
        );
    }
}

fn run_profile(modes: &str) {
    if modes == "all" || modes == "latency" {
        for mode in [
            "baseline", "feature", "scope", "nested", "combined", "check",
        ] {
            println!("场景 {mode}");
            run(|| match mode {
                "baseline" => black_box(7_u64).wrapping_mul(3),
                "feature" => operation(black_box(7)),
                "scope" => WorkProbe::measure(|| operation(black_box(7))).0,
                "nested" => {
                    WorkProbe::measure(|| WorkProbe::measure(|| operation(black_box(7))))
                        .0
                        .0
                }
                "combined" => {
                    AllocationProbe::measure(|| {
                        CopyProbe::measure(|| {
                            ContentionProbe::measure(|| {
                                WorkProbe::measure(|| operation(black_box(7)))
                            })
                        })
                    })
                    .0
                    .0
                    .0
                    .0
                }
                _ => {
                    let (result, work) = WorkProbe::measure(|| operation(black_box(7)));
                    work.check_max_iterations(1).unwrap();
                    result
                }
            });
        }
    }
    if modes == "all" || modes == "work" {
        let (result, work) = WorkProbe::measure(|| operation(black_box(7)));
        work.check_max_iterations(1).unwrap();
        println!("{result} {work:?}");
    }
    if modes == "all" || modes == "arena" {
        let arena = bumpalo::Bump::with_capacity(4096);
        let ((_, stats), heap) = AllocationProbe::measure(|| {
            ArenaProbe::measure(&arena, || {
                black_box(arena.alloc_slice_fill_copy(256, 7u8));
            })
        });
        stats.check_zero_growth().unwrap();
        stats.check_max_consumed_bytes(256).unwrap();
        heap.check_zero_heap_activity().unwrap();
        println!("{stats:?} {heap:?}");
    }
    if modes == "all" || modes == "contention" {
        let lock = std::sync::Mutex::new(0u64);
        let (_, stats) = ContentionProbe::measure(|| {
            ContentionProbe::record_lock_attempt();
            black_box(*lock.lock().unwrap());
        });
        assert!(stats.check_zero_locks().is_err());
        println!("{stats:?}");
    }
}

#[allow(dead_code)]
fn main() {
    run_profile(&std::env::args().nth(1).unwrap_or_else(|| "all".to_owned()));
}
