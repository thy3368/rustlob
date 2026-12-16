//! 独立进程运行 cargo run --release -p entity --example kernel_guard_profile
#![allow(
    clippy::print_stdout,
    clippy::disallowed_macros,
    clippy::indexing_slicing
)]
use std::hint::black_box;
use std::time::Instant;

use entity::harness::alloc_guard;
use entity::harness::kernel_guard::{KernelError, KernelProbe, snapshot};

#[global_allocator]
static ALLOCATOR: alloc_guard::Guard = alloc_guard::Guard;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    alloc_guard::AllocationProbe::assert_installed();
    let mut samples = vec![0u128; 100_000];
    let probe = match KernelProbe::calibrate() {
        Ok(probe) => probe,
        Err(KernelError::Unsupported) => {
            println!("kernel=unsupported");
            return Ok(());
        }
        Err(err) => return Err(err.into()),
    };
    let measure = || {
        probe.measure(|| {
            black_box(());
            Ok::<_, KernelError>(())
        })
    };
    for _ in 0..1000 {
        black_box(measure()?);
    }
    // 先单独检查探针自身的堆活动，避免 TLS 计数影响延迟。
    let (result, stats) = alloc_guard::AllocationProbe::measure(|| {
        for _ in 0..samples.len() {
            black_box(measure()?);
        }
        Ok::<_, KernelError>(())
    });
    result?;
    stats.check_zero_heap_activity()?;
    let start = snapshot()?;
    for ns in &mut samples {
        let now = Instant::now();
        black_box(measure()?);
        *ns = now.elapsed().as_nanos();
    }
    let delta = snapshot()?.delta(start);
    samples.sort_unstable();
    // 外层统计还包含一次结束快照。
    println!(
        "samples={} p50_ns={} p99_ns={} p999_ns={} total={delta:?} {stats:?}",
        samples.len(),
        samples[49999],
        samples[98999],
        samples[99899]
    );
    Ok(())
}
