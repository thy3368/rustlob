//! cargo run --release -p entity --example replayable_domain_event_v6_profile
#![allow(clippy::print_stdout, clippy::disallowed_macros)] // 独立示例通过标准输出报告测量值。
use std::hint::black_box;
use std::time::Instant;

use bumpalo::Bump;
use entity::harness::alloc_guard::{AllocationProbe, Guard};
use entity::{ReplayErrorV6 as Error, ReplayableDomainEventV6 as Event};
use rkyv::util::AlignedVec;
#[global_allocator]
static GLOBAL: Guard = Guard;
const N: u32 = 100_000;

fn build(arena: &Bump) -> Result<Event<'_>, Error> {
    let mut e = Event::new_updated_in(arena, 3, 128, 1000, 100, 101, 10001, 1)?;
    e.add_u64(1, Some(100), Some(60))?;
    e.add_str(2, Some("OPEN"), Some("PARTIALLY_FILLED"))?;
    e.add_u64(3, Some(0), Some(40))?;
    Ok(e)
}

fn measure(name: &str, mut run: impl FnMut() -> Result<(), Error>) -> Result<(), Error> {
    run()?;
    let start = Instant::now();
    for _ in 0..N {
        run()?;
    }
    let ns = start
        .elapsed()
        .as_nanos()
        .checked_div(u128::from(N))
        .unwrap_or_default();
    let (result, stats) = AllocationProbe::measure(|| (0..N).try_for_each(|_| run()));
    result?;
    println!(
        "{name}  {ns} ns/次  总分配次数 {}  总分配字节 {}",
        stats.allocation_count(),
        stats.allocation_bytes()
    );
    Ok(())
}

fn main() -> Result<(), Error> {
    AllocationProbe::assert_installed();
    let mut arena = Bump::with_capacity(4096);
    measure("构造与追加", || {
        arena.reset();
        black_box(build(&arena)?);
        Ok(())
    })?;
    arena.reset();
    let event = build(&arena)?;
    let mut buffer = AlignedVec::with_capacity(4096);
    let (first, cold) = AllocationProbe::measure(|| event.encode_into(&mut buffer));
    first?;
    println!(
        "首次编码分配 {} 次，共 {} 字节",
        cold.allocation_count(),
        cold.allocation_bytes()
    );
    measure("预热后编码", || {
        black_box(event.encode_into(&mut buffer)?);
        Ok(())
    })?;
    println!(
        "每阶段 {N} 次，{} 个字段，归档 {} 字节",
        event.field_change_count(),
        buffer.len()
    );
    measure("校验", || {
        black_box(Event::view(black_box(&buffer))?);
        Ok(())
    })?;
    let view = Event::view(&buffer)?;
    let mut seed = 17u32;
    measure("随机查询", || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        black_box(view.field(black_box(((seed % 3) as u16).saturating_add(1))));
        Ok(())
    })?;
    measure("正向回放", || {
        for pair in view.iter_new() {
            black_box(pair);
        }
        Ok(())
    })?;
    measure("逆向回滚", || {
        for pair in view.iter_old().rev() {
            black_box(pair);
        }
        Ok(())
    })
}
