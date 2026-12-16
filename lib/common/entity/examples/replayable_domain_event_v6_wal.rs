//! cargo run -p entity --example replayable_domain_event_v6_wal
#![allow(clippy::print_stdout, clippy::disallowed_macros)] // 独立示例通过标准输出展示回放。

use std::error::Error;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs, io};

use bumpalo::Bump;
use entity::{ReplayErrorV6, ReplayableDomainEventV6 as Event};
use rewal::{SyncMode, Wal};
use rkyv::util::AlignedVec;

const BUSINESS_LSN: u64 = 101;
const PREVIOUS_LSN: u64 = 100;
const ENTITY_ID: u64 = 10_001;
const LOGICAL_TS: u64 = 1_000;
const REMAINING: u16 = 1;
const STATUS: u16 = 2;
const FILLED: u16 = 3;

struct TempDir(PathBuf);

impl TempDir {
    #[allow(clippy::disallowed_methods)] // 时钟只用于生成临时目录名。
    fn new() -> Result<Self, Box<dyn Error>> {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let path =
            std::env::temp_dir().join(format!("entity-v6-wal-{}-{stamp}", std::process::id()));
        fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Order<'a> {
    remaining: u64,
    status: &'a str,
    filled: u64,
}

impl<'a> Order<'a> {
    fn apply(&mut self, id: u16, slot: Option<u64>, status: Option<&'a str>) -> io::Result<()> {
        match (id, slot, status) {
            (REMAINING, Some(value), _) => self.remaining = value,
            (STATUS, Some(_), Some(value)) => self.status = value,
            (FILLED, Some(value), _) => self.filled = value,
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("字段 {id} 缺少回放值或无法识别"),
                ));
            }
        }
        println!("  字段 {id} → {self:?}");
        Ok(())
    }
}

const BEFORE: Order<'static> = Order {
    remaining: 100,
    status: "OPEN",
    filled: 0,
};
const AFTER: Order<'static> = Order {
    remaining: 60,
    status: "PARTIALLY_FILLED",
    filled: 40,
};

fn write_event(path: &Path) -> Result<u64, Box<dyn Error>> {
    let arena = Bump::new();
    let mut event = Event::new_updated_in(
        &arena,
        3,
        128,
        LOGICAL_TS,
        PREVIOUS_LSN,
        BUSINESS_LSN,
        ENTITY_ID,
        1,
    )?;
    event.add_u64(REMAINING, Some(BEFORE.remaining), Some(AFTER.remaining))?;
    event.add_str(STATUS, Some(BEFORE.status), Some(AFTER.status))?;
    event.add_u64(FILLED, Some(BEFORE.filled), Some(AFTER.filled))?;

    let mut archive = AlignedVec::new();
    event.encode_into(&mut archive)?;
    let wal = Wal::open(path).sync_mode(SyncMode::Never).build()?;
    // append 接收拥有所有权的字节，直接保存 rkyv 归档。
    let physical_lsn = wal.append(archive.to_vec())?;
    // 先等待后台写入，再同步磁盘。
    wal.flush()?;
    wal.sync()?;
    Ok(physical_lsn)
}

fn main() -> Result<(), Box<dyn Error>> {
    let temp = TempDir::new()?;
    let path = temp.0.join("events.wal");
    let physical_lsn = write_event(&path)?;

    let wal = Wal::open(&path).sync_mode(SyncMode::Never).build()?;
    let mut records = wal.iterator(0)?;
    let mut aligned: AlignedVec = AlignedVec::new();
    let mut count = 0usize;
    while let Some(record) = records.next()? {
        count = count.saturating_add(1);
        assert_eq!(record.lsn, physical_lsn);

        // WAL payload 复制到可复用的对齐缓冲区，此后的视图直接借用归档。
        aligned.clear();
        aligned.extend_from_slice(&record.payload);
        let view = Event::view(&aligned)?;
        assert_eq!(view.lsn.to_native(), BUSINESS_LSN);
        assert!(view.verify_version(PREVIOUS_LSN));
        assert_eq!(view.entity_id.to_native(), ENTITY_ID);
        assert_eq!(view.logical_ts.to_native(), LOGICAL_TS);
        assert_eq!(
            (view.domain_event_type, view.t, view.p, view.entity_type),
            (0, 0, 0, 1)
        );
        assert_eq!(
            (
                view.command_index.to_native(),
                view.previous_command_index.to_native()
            ),
            (0, 0)
        );
        assert!(view.is_updated());
        assert_eq!(view.field_change_count(), 3);

        let field = |id| view.field(id).ok_or(ReplayErrorV6::MissingField(id));
        let remaining = field(REMAINING)?.u64_values()?;
        let status = field(STATUS)?.str_values()?;
        let filled = field(FILLED)?.u64_values()?;
        assert_eq!(remaining, (Some(BEFORE.remaining), Some(AFTER.remaining)));
        assert_eq!(status, (Some(BEFORE.status), Some(AFTER.status)));
        assert_eq!(filled, (Some(BEFORE.filled), Some(AFTER.filled)));

        println!(
            "物理 LSN {}，业务 LSN {}，前一版本 {}，实体 ID {}",
            record.lsn, view.lsn, view.previous_lsn, view.entity_id
        );
        println!("字段 {REMAINING} 剩余数量 {remaining:?}");
        println!("字段 {STATUS} 订单状态 {status:?}");
        println!("字段 {FILLED} 已成交数量 {filled:?}");

        // 迭代器返回原始槽。字符串槽保存偏移和长度，字符串由视图借用。
        let mut order = BEFORE;
        println!("正向回放");
        for (meta, slot) in view.iter_new() {
            order.apply(meta.field_id(), slot, status.1)?;
        }
        assert_eq!(order, AFTER);

        println!("逆向回滚");
        for (meta, slot) in view.iter_old().rev() {
            order.apply(meta.field_id(), slot, status.0)?;
        }
        assert_eq!(order, BEFORE);
    }
    assert_eq!(count, 1);
    Ok(())
}
