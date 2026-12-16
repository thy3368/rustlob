use std::hint::black_box;

use bumpalo::Bump;
use entity::harness::alloc_guard::{self, AllocationProbe};
use entity::harness::arena_guard::ArenaProbe;
use entity::harness::kernel_guard::{KernelError, KernelProbe};
use entity::harness::latency_guard::{LatencyConfig, LatencyProbe};

#[global_allocator]
static ALLOCATOR: alloc_guard::Guard = alloc_guard::Guard;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub const EVENTS: usize = 100;
pub const FIELDS: usize = EVENTS * (EVENTS + 1) / 2;
pub const ARENA: usize = 2 * 1024 * 1024;
const BATCHES: usize = 1000;

// 每个 profile 可执行文件在独立进程中运行，冷、热测量共享一次校准。
pub fn kernel_probe() -> Result<Option<&'static KernelProbe>> {
    static PROBE: std::sync::LazyLock<std::result::Result<KernelProbe, KernelError>> =
        std::sync::LazyLock::new(KernelProbe::calibrate);
    match &*PROBE {
        Ok(probe) => Ok(Some(probe)),
        Err(KernelError::Unsupported) => Ok(None),
        Err(err) => Err((*err).into()),
    }
}

pub fn profile(name: &str, mut batch: impl FnMut() -> Result<()>) -> Result<()> {
    AllocationProbe::assert_installed();
    latency(name, &mut batch)?;

    let (result, stats) = AllocationProbe::measure(|| (0..BATCHES).try_for_each(|_| batch()));
    result?;
    println!("{name} {stats:?}");
    stats.check_zero_heap_activity()?;

    if let Some(probe) = kernel_probe()? {
        let (_, hot) = probe.measure(|| (0..BATCHES).try_for_each(|_| batch()))?;
        println!("{name} hot={hot:?}");
        hot.check_zero_syscalls()?;
        hot.check_zero_page_faults()?;
    } else {
        println!("{name} kernel=unsupported");
    }
    Ok(())
}

pub fn arena() -> Bump {
    black_box(Bump::with_capacity(ARENA))
}

// 保留每轮原有的批次数和预热次数。
pub fn latency(name: &str, batch: impl FnMut() -> Result<()>) -> Result<()> {
    let mut probe = LatencyProbe::new(LatencyConfig {
        warmup: 10,
        samples: BATCHES,
        batch_size: 1,
        rounds: 1,
    })
    .map_err(|_| "无法初始化延迟探针")?;
    let report = probe.run(batch).map_err(|failure| failure.error)?;
    let stats = report.rounds.first().ok_or("延迟探针未完成采样")?;
    println!(
        "{name} p50_ns={} p99_ns={} p999_ns={} batches_s={} timer_cost_ns={}",
        stats.p50_ns,
        stats.p99_ns,
        stats.p999_ns,
        stats.operations_per_second,
        report.timer_cost_ns
    );
    Ok(())
}

pub fn arena_phase<T>(
    name: &str,
    bump: &Bump,
    run: impl FnOnce() -> Result<T>,
) -> Result<(T, usize)> {
    let (result, stats) = ArenaProbe::measure(bump, run);
    let result = result?;
    println!("{name} arena={stats:?}");
    stats
        .check_zero_growth()
        .map_err(|failure| format!("{name}: {failure:?}"))?;
    Ok((result, stats.consumed_bytes.ok_or("Arena 消耗不可用")?))
}
