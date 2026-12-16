//! cargo run -p entity --example replayable_domain_event_v2

use std::fmt::Write;
use std::str::from_utf8;

use bumpalo::Bump;
use bumpalo::collections::Vec as BumpVec;
use entity::{ReplayFieldChangeV2, ReplayableDomainEventV2};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    const EVENT_COUNT: usize = 100;
    let mut bump = Bump::with_capacity(2 * 1024 * 1024);
    {
        let mut events = BumpVec::with_capacity_in(EVENT_COUNT, &bump);
        // 构造函数会复制字节，因此可在所有字段间复用格式化缓冲区。
        let mut name = String::with_capacity(32);
        let mut old = String::with_capacity(16);
        let mut new = String::with_capacity(16);

        for count in 1..=EVENT_COUNT {
            // 每条命令只产生一个事件，用 LSN 标识事件。
            let id = count as u64;
            let mut event =
                ReplayableDomainEventV2::new_updated_in(&bump, count, id, id - 1, id, 1, 1);
            for field in 1..=count {
                let value = count * 1000 + field;
                name.clear();
                old.clear();
                new.clear();
                write!(name, "field_{field}")?;
                write!(old, "{value}")?;
                write!(new, "{}", value + 1)?;
                event.add_field_change(ReplayFieldChangeV2::new(
                    ReplayFieldChangeV2::field_name_from_str(&name),
                    old.as_bytes(),
                    new.as_bytes(),
                    12,
                ));
            }
            events.push(event);
        }

        // 全部事件构建完成后再逐个回读，验证每个事件保留了自己的字段。
        assert_eq!(events.len(), EVENT_COUNT);
        let mut verified = 0;
        for (index, event) in events.iter().enumerate() {
            let count = index + 1;
            assert_eq!(event.lsn, count as u64);
            assert_eq!(event.field_change_count(), count);
            for (offset, change) in event.field_changes.iter().enumerate() {
                let expected = count * 1000 + offset + 1;
                let before = from_utf8(change.old_value_bytes())?.parse::<usize>()?;
                let after = from_utf8(change.new_value_bytes())?.parse::<usize>()?;
                assert_eq!((before, after), (expected, expected + 1));
                verified += 1;
                if offset == 0 {
                    println!(
                        "事件 ID={} 字段数={count} {}={before} -> {after}",
                        event.lsn,
                        change.field_name_as_str()?
                    );
                }
            }
        }
        assert_eq!(verified, 5050);
        println!("已验证 {verified} 个字段的新旧值");
    }
    bump.reset();
    Ok(())
}
