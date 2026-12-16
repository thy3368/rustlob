//! cargo run --release -p entity --example replayable_domain_event_v2_profile
#![allow(
    clippy::print_stdout,
    clippy::disallowed_macros, // 示例在测量区外格式化并输出统计。
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]
mod replay_profile;
use std::fmt::Write;
use std::hint::black_box;
use std::mem::size_of;
use std::str::from_utf8;

use bincode::Options;
use bumpalo::Bump;
use bumpalo::collections::Vec as BumpVec;
use entity::{ReplayFieldChangeV2 as Change, ReplayableDomainEventV2 as Event};
use replay_profile::*;

struct Scratch {
    name: String,
    old: String,
    new: String,
}
impl Scratch {
    fn build<'a>(&mut self, bump: &'a Bump) -> Result<BumpVec<'a, Event<'a>>> {
        let Self { name, old, new } = self;
        let mut events = BumpVec::with_capacity_in(EVENTS, bump);
        for count in 1..=EVENTS {
            let id = count as u64;
            let mut event = Event::new_updated_in(bump, count, id, id - 1, id, 1, 1);
            for field in 1..=count {
                let value = count * 1000 + field;
                name.clear();
                old.clear();
                new.clear();
                write!(name, "field_{field}")?;
                write!(old, "{value}")?;
                write!(new, "{}", value + 1)?;
                event.add_field_change(Change::new(
                    Change::field_name_from_str(name),
                    old.as_bytes(),
                    new.as_bytes(),
                    12,
                ));
            }
            assert_eq!(event.field_changes.capacity(), count);
            events.push(event);
        }
        Ok(events)
    }
}

fn encode(events: &[Event<'_>], out: &mut Vec<u8>) -> Result<()> {
    out.clear();
    for e in events {
        bincode::serialize_into(&mut *out, e)?;
    }
    Ok(())
}
fn decode<'a>(bytes: &[u8], bump: &'a Bump) -> Result<BumpVec<'a, Event<'a>>> {
    let mut decoder = bincode::Deserializer::from_slice(
        bytes,
        bincode::DefaultOptions::new().with_fixint_encoding(),
    );
    let mut events = BumpVec::with_capacity_in(EVENTS, bump);
    for _ in 0..EVENTS {
        events.push(Event::deserialize_in(bump, &mut decoder)?);
    }
    Ok(events)
}

fn main() -> Result<()> {
    let mut scratch = Scratch {
        name: String::with_capacity(32),
        old: String::with_capacity(16),
        new: String::with_capacity(16),
    };
    // 静态字段名只在启动时准备，查找不包含格式化。
    static NAMES: std::sync::LazyLock<Vec<String>> =
        std::sync::LazyLock::new(|| (1..=EVENTS).map(|i| format!("field_{i}")).collect());
    let names = std::sync::LazyLock::force(&NAMES);
    for round in 1..=5 {
        println!("round={round}");
        for touch in [false, true] {
            let mut bump = arena();
            if touch {
                black_box(bump.alloc_slice_fill_copy(ARENA, 1u8));
                bump.reset();
            }
            let mut build = || -> Result<_> {
                let before = std::time::Instant::now();
                black_box(scratch.build(&bump)?);
                Ok(before.elapsed())
            };
            let (elapsed, cold) = match kernel_probe()? {
                Some(probe) => {
                    let (elapsed, measurement) = probe.measure(build)?;
                    (elapsed, Some(measurement))
                }
                None => (build()?, None),
            };
            println!("cold pretouch={touch} elapsed={elapsed:?} kernel={cold:?}");
            bump.reset();
            replay_profile::arena_phase(
                if touch { "build_touch" } else { "build_reuse" },
                &bump,
                || scratch.build(&bump),
            )?;
            profile(if touch { "build_touch" } else { "build" }, || {
                bump.reset();
                black_box(scratch.build(&bump)?);
                Ok(())
            })?;
        }
        let source = arena();
        let (events, used) =
            replay_profile::arena_phase("build", &source, || scratch.build(&source))?;
        assert_eq!(
            used,
            size_of::<Change>() * FIELDS + std::mem::size_of_val(events.as_slice())
        );
        assert_eq!(
            events.iter().map(Event::field_change_count).sum::<usize>(),
            FIELDS
        );
        println!(
            "field_B={} fields_B={} arena_used_B={used} arena_reserved_B={}",
            size_of::<Change>(),
            size_of::<Change>() * FIELDS,
            source.allocated_bytes()
        );
        profile("lookup", || {
            for e in black_box(&events) {
                for name in &names[..e.field_change_count()] {
                    black_box(e.required_u64_field(name)?);
                }
            }
            Ok(())
        })?;
        profile("replay", || {
            for e in black_box(&events) {
                for c in e.field_changes.iter() {
                    black_box((
                        from_utf8(c.old_value_bytes())?.parse::<u64>()?,
                        from_utf8(c.new_value_bytes())?.parse::<u64>()?,
                    ));
                }
            }
            Ok(())
        })?;
        let mut bytes = Vec::with_capacity(53 * EVENTS + 165 * FIELDS);
        encode(&events, &mut bytes)?;
        println!("wire_B={}", bytes.len());
        profile("encode", || {
            encode(black_box(&events), &mut bytes)?;
            black_box(&bytes);
            Ok(())
        })?;
        let mut target = arena();
        assert_eq!(
            replay_profile::arena_phase("decode", &target, || decode(&bytes, &target))?.0,
            events
        );
        profile("decode", || {
            target.reset();
            black_box(decode(black_box(&bytes), &target)?);
            Ok(())
        })?;
        // 用等量原始空间推进游标，避免把字段构造计入重置。
        let layout = std::alloc::Layout::from_size_align(used, 8)?;
        // 单次重置短于时钟分辨率，每个样本合并 100 次，结果单位为整组。
        target.reset();
        profile("reset_x100", || {
            for _ in 0..100 {
                black_box(target.alloc_layout(layout));
                target.reset();
            }
            Ok(())
        })?;
    }
    Ok(())
}
