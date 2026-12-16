//! cargo run --release -p entity --example replayable_domain_event_v3_profile
#![allow(
    clippy::print_stdout,
    clippy::disallowed_macros, // 示例在测量区外格式化并输出统计。
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]
mod replay_profile;
use std::hint::black_box;
use std::mem::size_of;

use bumpalo::Bump;
use bumpalo::collections::Vec as BumpVec;
use entity::{
    ReplayFieldChangeV2, ReplayFieldChangeV3, ReplayFieldRefV3, ReplayFieldTypeV3 as Kind,
    ReplayableDomainEventV3 as Event,
};
use replay_profile::*;

type Batch<'a> = BumpVec<'a, Event<'a>>;
const NUMERIC: u8 = 0;
const MIXED: u8 = 1;
const ORDER: u8 = 2;
const BALANCE: u8 = 3;

// 同一实体内每组字段模拟一个订单或一个币种的变更。
fn build<const LOAD: u8>(arena: &Bump) -> Result<Batch<'_>> {
    let mut events = BumpVec::with_capacity_in(EVENTS, arena);
    for count in 1..=EVENTS {
        let n = count as u64;
        let capacity = match LOAD {
            NUMERIC => 0,
            MIXED => count / 4 * 35 + usize::from(count % 4 >= 2) * 3,
            ORDER => count / 4 * 10,
            _ => count * 32,
        };
        let mut event = Event::new_updated_in(arena, count, capacity, n, n - 1, n, 1, LOAD)?;
        for id in 1..=count as u16 {
            let x = n * 1000 + u64::from(id);
            match (LOAD, id % 4) {
                (MIXED, 1) => event.add_bool(id, Some(false), Some(true))?,
                (MIXED, 2) => event.add_bytes(id, None, Some(b"BTC"))?,
                (MIXED, 0) | (BALANCE, 0 | 2) => {
                    event.add_i128(id, Some(-i128::from(x)), Some(i128::from(x)))?
                }
                (BALANCE, _) => event.add_u128(id, Some(u128::from(x)), Some(u128::from(x + 1)))?,
                (ORDER, 0) => event.add_str(id, Some("open"), Some("filled"))?,
                (ORDER, 3) => event.add_u32(id, Some(10), Some(0))?,
                _ => event.add_u64(id, Some(x), Some(x + 1))?,
            }
        }
        events.push(event);
    }
    Ok(events)
}

fn consume(f: ReplayFieldRefV3<'_>) -> Result<()> {
    match f.change.field_type() {
        Kind::U64 => {
            black_box(f.u64_values()?);
        }
        Kind::Bool => {
            black_box(f.bool_values()?);
        }
        Kind::U32 => {
            black_box(f.u32_values()?);
        }
        Kind::I128 => {
            black_box(f.i128_values()?);
        }
        Kind::U128 => {
            black_box(f.u128_values()?);
        }
        Kind::Bytes => {
            black_box(f.bytes_values()?);
        }
        Kind::Str => {
            black_box(f.str_values()?);
        }
        _ => return Err("未知负载字段".into()),
    }
    Ok(())
}

fn replay(events: &Batch<'_>, mut apply: impl FnMut(usize, u16, u64, u64)) -> Result<()> {
    for (i, event) in events.iter().enumerate() {
        for f in event.field_changes() {
            match (f.field_id(), f.field_type(), f.slots()) {
                (id @ 1..=100, Kind::U64, (Some(old), Some(new))) => apply(i, id, old, new),
                _ => return Err("未知数值字段".into()),
            }
        }
    }
    Ok(())
}

fn run<const LOAD: u8>(round: usize, name: &str) -> Result<()> {
    let mut bump = arena();
    profile(&format!("{name}_build"), || {
        bump.reset();
        black_box(build::<LOAD>(&bump)?);
        Ok(())
    })?;
    bump.reset();
    let free = bump.chunk_capacity();
    let events = build::<LOAD>(&bump)?;
    let used = free - bump.chunk_capacity();
    let mut ends = [0; EVENTS + 1];
    for (i, event) in events.iter().enumerate() {
        ends[i + 1] = ends[i] + event.encoded_len();
    }
    let len = ends[EVENTS];
    if LOAD == NUMERIC {
        assert_eq!(len, 58 * EVENTS + 20 * FIELDS);
        assert_eq!(used, 24 * FIELDS + std::mem::size_of_val(events.as_slice()));
    }
    println!(
        "round={round} load={name} field_B=24 encoded_B={len} arena_used_B={used} arena_reserved_B={}",
        bump.allocated_bytes()
    );
    // 固定种子生成查询序列，每批恰好执行 5050 次按 ID 查询。
    let mut seed = 42u32;
    let mut queries = [0u16; FIELDS];
    let mut ids = queries.iter_mut();
    for count in 1..=EVENTS {
        for id in ids.by_ref().take(count) {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            *id = (seed as usize % count + 1) as u16;
        }
    }
    profile(&format!("{name}_random"), || {
        let mut ids = queries.iter();
        for e in &events {
            for &id in ids.by_ref().take(e.field_change_count()) {
                consume(e.field(id).ok_or("缺少字段")?)?;
            }
        }
        Ok(())
    })?;
    profile(&format!("{name}_replay"), || {
        if LOAD == NUMERIC {
            return replay(black_box(&events), |_, _, old, new| {
                black_box((old, new));
            });
        }
        for e in &events {
            for f in e.iter() {
                consume(f)?
            }
        }
        Ok(())
    })?;
    let mut buf = vec![0; len];
    profile(&format!("{name}_encode"), || {
        for (i, e) in events.iter().enumerate() {
            e.encode_into(&mut buf[ends[i]..ends[i + 1]])?;
        }
        black_box(&buf);
        Ok(())
    })?;
    drop(events);
    profile(&format!("{name}_decode"), || {
        bump.reset();
        let mut batch = BumpVec::with_capacity_in(EVENTS, &bump);
        for w in ends.windows(2) {
            batch.push(Event::decode_in(&bump, &buf[w[0]..w[1]])?)
        }
        black_box(batch);
        Ok(())
    })?;
    profile(&format!("{name}_borrow"), || {
        for w in ends.windows(2) {
            let view = Event::view(&buf[w[0]..w[1]])?;
            for f in view.iter() {
                consume(f)?
            }
        }
        Ok(())
    })
}
fn main() -> Result<()> {
    assert_eq!(size_of::<ReplayFieldChangeV3>(), 24);
    assert!(size_of::<ReplayFieldChangeV3>() * 100 <= size_of::<ReplayFieldChangeV2>() * 15);
    for round in 1..=5 {
        run::<NUMERIC>(round, "numeric")?;
        run::<MIXED>(round, "mixed")?;
        run::<ORDER>(round, "order")?;
        run::<BALANCE>(round, "balance")?;
    }
    Ok(())
}
#[test]
fn matches_v2_in_event_and_field_order() -> Result<()> {
    use std::str::from_utf8;

    use entity::ReplayableDomainEventV2;
    let bump = arena();
    let mut expected = Vec::with_capacity(FIELDS);
    for count in 1..=EVENTS {
        let id = count as u64;
        let mut event = ReplayableDomainEventV2::new_updated_in(&bump, count, id, id - 1, id, 1, 1);
        for field in 1..=count {
            let value = count * 1000 + field;
            event.add_field_change(ReplayFieldChangeV2::new(
                ReplayFieldChangeV2::field_name_from_str(&format!("field_{field}")),
                value.to_string().as_bytes(),
                (value + 1).to_string().as_bytes(),
                12,
            ));
        }
        for c in event.field_changes.iter() {
            let field = c
                .field_name_as_str()?
                .strip_prefix("field_")
                .ok_or("字段名前缀")?
                .parse::<u16>()?;
            expected.push((
                event.lsn,
                field,
                from_utf8(c.old_value_bytes())?.parse::<u64>()?,
                from_utf8(c.new_value_bytes())?.parse::<u64>()?,
            ));
        }
    }
    let mut actual = Vec::with_capacity(FIELDS);
    replay(&build::<NUMERIC>(&arena())?, |i, id, old, new| {
        actual.push((i as u64 + 1, id, old, new))
    })?;
    assert_eq!(actual.len(), FIELDS);
    assert_eq!(actual, expected);
    Ok(())
}
