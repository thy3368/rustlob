use std::hint::black_box;
use std::time::Instant;

use bumpalo::Bump;
use entity::harness::alloc_guard::{self, AllocationStats};
use entity::harness::kernel_guard::{self, KernelError};

#[global_allocator]
static ALLOCATOR: alloc_guard::Guard = alloc_guard::Guard;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub const EVENTS: usize = 100;
pub const FIELDS: usize = EVENTS * (EVENTS + 1) / 2;
pub const ARENA: usize = 2 * 1024 * 1024;
const BATCHES: usize = 1000;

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
        "{name} p50_ns={} p99_ns={} batches_s={rate}",
        ns[499], ns[989]
    );

    alloc_guard::reset();
    alloc_guard::enable();
    let result = (0..BATCHES).try_for_each(|_| batch());
    alloc_guard::disable();
    result?;
    let stats = alloc_guard::detailed_snapshot();
    println!("{name} {stats:?}");
    assert_eq!(stats, AllocationStats::default(), "{name}");

    match kernel_guard::baseline() {
        Ok(base) => {
            let start = kernel_guard::snapshot()?;
            for _ in 0..BATCHES {
                batch()?;
            }
            let hot = kernel_guard::snapshot()?.delta(start);
            println!(
                "{name} base={base:?} hot={hot:?} extra_unix={} extra_mach={}",
                hot.unix_syscalls.saturating_sub(base.unix_syscalls),
                hot.mach_syscalls.saturating_sub(base.mach_syscalls)
            );
        }
        Err(KernelError::Unsupported) => println!("{name} kernel=unsupported"),
        Err(err) => return Err(err.into()),
    }
    Ok(())
}

pub fn arena() -> Bump {
    black_box(Bump::with_capacity(ARENA))
}
