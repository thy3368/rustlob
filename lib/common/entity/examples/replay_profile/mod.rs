use std::hint::black_box;
use std::time::Instant;

use bumpalo::Bump;
use entity::harness::alloc_guard::{self, AllocationProbe};
use entity::harness::kernel_guard::{KernelError, KernelProbe};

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
    for _ in 0..10 {
        batch()?;
    }
    let mut ns = [0u128; BATCHES];
    for sample in &mut ns {
        let start = Instant::now();
        batch()?;
        *sample = start.elapsed().as_nanos();
    }
    ns.sort_unstable();
    let rate = 1_000_000_000 * BATCHES as u128 / ns.iter().sum::<u128>().max(1);
    println!(
        "{name} p50_ns={} p99_ns={} p999_ns={} batches_s={rate}",
        ns[499], ns[989], ns[998]
    );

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
