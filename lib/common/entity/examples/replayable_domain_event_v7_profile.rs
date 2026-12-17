//! cargo run --release -p entity --example replayable_domain_event_v7_profile
#![feature(allocator_api)]
#![allow(clippy::print_stdout, clippy::disallowed_macros)]
use std::alloc::{Allocator, Global};
use std::hint::black_box;
use std::time::Instant;

use bumpalo::Bump;
use entity::harness::alloc_guard::{AllocationProbe, Guard};
use entity::{ReplayErrorV7 as Error, ReplayableDomainEventV7 as Event};

#[global_allocator]
static GLOBAL: Guard = Guard;
const N: u32 = 100_000;

fn profile<A: Allocator + Clone>(name: &str, alloc: A) -> Result<(), Error> {
    let mut event = Event::new_updated_in(alloc, 3, 32, 1000, 100, 101, 10001, 1)?;
    let mut out = rkyv::util::AlignedVec::with_capacity(512);
    let mut cycle = || {
        event.clear_fields();
        event.add_u64(1, Some(100), Some(black_box(60)))?;
        event.add_str(2, Some("OPEN"), Some("PARTIALLY_FILLED"))?;
        event.add_u64(9, None, Some(40))?;
        event.encode_into(&mut out)?;
        let view = Event::view(black_box(&out))?;
        black_box(view.required_str_field(2)?);
        black_box(view.index_in(&mut [0; 10])?.field(9));
        Ok::<_, Error>(())
    };
    cycle()?;
    let start = Instant::now();
    let (result, stats) = AllocationProbe::measure(|| (0..N).try_for_each(|_| cycle()));
    result?;
    let ns = start.elapsed().as_secs_f64() * 1e9 / f64::from(N);
    println!(
        "{name} 写入、归档、校验和索引读取 {ns:.1} ns/次，{} 字节，{stats:?}",
        out.len()
    );
    Ok(())
}
fn main() -> Result<(), Error> {
    AllocationProbe::assert_installed();
    profile("Global", Global)?;
    profile("Bump", &Bump::new())
}
