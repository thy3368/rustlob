use std::collections::BTreeMap;
use std::fs;
use std::marker::PhantomData;
use std::path::Path;

use rewal::{Batch, SyncMode, Wal};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::log_entry::LogEntry;
use super::log_entry_repo::LogEntryRepo;
use crate::{LogEntrySequencer, PartyId, PartyIdError};

const RECORD_VERSION: u8 = 5;
const FRAME_HEADER_LEN: usize = 24;

#[derive(Debug, Error)]
pub enum RewalLogEntryRepoError {
    #[error("WAL I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("WAL error: {0}")]
    Wal(#[from] rewal::Error),
    #[error("record codec error: {0}")]
    Codec(#[from] bincode::Error),
    #[error("empty log batch")]
    EmptyBatch,
    #[error("LSN {next} does not follow {previous}")]
    LsnOrder { previous: u64, next: u64 },
    #[error("corrupt log record: {0}")]
    CorruptRecord(&'static str),
    #[error("incomplete WAL tail")]
    IncompleteTail,
    #[error("WAL sync failed: {0}")]
    Sync(rewal::Error),
    #[error("repository requires reopening after an uncertain write")]
    UncertainWrite,
    #[error(transparent)]
    InvalidPartyId(#[from] PartyIdError),
}

#[derive(Serialize, Deserialize)]
struct StoredRecord<P> {
    version: u8,
    lsn: u64,
    logical_ts: u64,
    request_id: u64,
    t: u8,
    p: u8,
    party_id: String,
    payload: P,
}

/// 同步持久化的日志仓库。业务 LSN 与 rewal 自身的物理 LSN 分开保存。
pub struct RewalLogEntryRepo<P> {
    wal: Wal,
    index: BTreeMap<u64, u64>,
    tail_lsn: Option<u64>,
    uncertain_write: bool,
    marker: PhantomData<P>,
}

impl<P: DeserializeOwned> RewalLogEntryRepo<P> {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, RewalLogEntryRepoError> {
        let path = path.as_ref();
        if path.exists() {
            check_wal_frames(&fs::read(path)?)?;
        }
        let wal = Wal::open(path).sync_mode(SyncMode::Never).build()?;
        let mut index = BTreeMap::new();
        let mut iterator = wal.iterator(0)?;
        let mut tail_lsn = None;
        while let Some(event) = iterator.next()? {
            let record: StoredRecord<P> = decode_record(&event.payload)?;
            if let Some(previous) = tail_lsn {
                if record.lsn <= previous {
                    return Err(RewalLogEntryRepoError::LsnOrder {
                        previous,
                        next: record.lsn,
                    });
                }
            }
            index.insert(record.lsn, event.lsn);
            tail_lsn = Some(record.lsn);
        }
        Ok(Self {
            wal,
            index,
            tail_lsn,
            uncertain_write: false,
            marker: PhantomData,
        })
    }
}

impl<P: Serialize + DeserializeOwned> LogEntryRepo<P> for RewalLogEntryRepo<P> {
    type Error = RewalLogEntryRepoError;

    fn append_batch(&mut self, entries: Vec<LogEntry<P>>) -> Result<(), Self::Error> {
        if self.uncertain_write {
            return Err(RewalLogEntryRepoError::UncertainWrite);
        }
        if entries.is_empty() {
            return Err(RewalLogEntryRepoError::EmptyBatch);
        }
        let mut previous = self.tail_lsn;
        for entry in &entries {
            if let Some(last) = previous {
                if entry.lsn() <= last {
                    return Err(RewalLogEntryRepoError::LsnOrder {
                        previous: last,
                        next: entry.lsn(),
                    });
                }
            }
            previous = Some(entry.lsn());
        }

        let first_lsn = entries[0].lsn();
        let last_lsn = entries[entries.len() - 1].lsn();
        let count = entries.len();
        let mut batch = Batch::with_capacity(count);
        let mut lsns = Vec::with_capacity(count);
        for entry in entries {
            lsns.push(entry.lsn());
            let record = StoredRecord {
                version: RECORD_VERSION,
                lsn: entry.lsn(),
                logical_ts: entry.logical_ts(),
                request_id: entry.request_id(),
                t: entry.topic(),
                p: entry.partition(),
                party_id: entry.party_id().to_owned(),
                payload: entry.into_payload(),
            };
            batch.add(bincode::serialize(&record)?);
        }
        let wal_last = match self.wal.append_batch(batch) {
            Ok(lsn) => lsn,
            Err(error) => {
                self.uncertain_write = true;
                return Err(error.into());
            }
        };
        if let Err(error) = self.wal.flush() {
            self.uncertain_write = true;
            return Err(error.into());
        }
        if let Err(error) = self.wal.sync() {
            self.uncertain_write = true;
            return Err(RewalLogEntryRepoError::Sync(error));
        }
        let wal_first = wal_last - count as u64 + 1;
        for (offset, lsn) in lsns.into_iter().enumerate() {
            self.index.insert(lsn, wal_first + offset as u64);
        }
        debug_assert_eq!(self.index.get(&first_lsn), Some(&wal_first));
        self.tail_lsn = Some(last_lsn);
        Ok(())
    }

    fn read_from(&self, from_lsn: u64, limit: usize) -> Result<Vec<LogEntry<P>>, Self::Error> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let Some((_, &wal_lsn)) = self.index.range(from_lsn..).next() else {
            return Ok(Vec::new());
        };
        let mut iterator = self.wal.iterator(wal_lsn)?;
        let mut result = Vec::with_capacity(limit.min(self.index.len()));
        while result.len() < limit {
            let Some(event) = iterator.next()? else { break };
            let record: StoredRecord<P> = decode_record(&event.payload)?;
            let party_id = PartyId::new(&record.party_id)?;
            result.push(LogEntrySequencer::from_metadata_with_topic(
                record.t,
                record.p,
                record.lsn,
                record.logical_ts,
                record.request_id,
                party_id,
                record.payload,
            ));
        }
        Ok(result)
    }
}

fn decode_record<P: DeserializeOwned>(
    bytes: &[u8],
) -> Result<StoredRecord<P>, RewalLogEntryRepoError> {
    let record: StoredRecord<P> = bincode::deserialize(bytes)?;
    if record.version != RECORD_VERSION {
        return Err(RewalLogEntryRepoError::CorruptRecord(
            "unsupported record version",
        ));
    }
    Ok(record)
}

// rewal 0.1.0 截断任何无法解码的尾帧；预检区分完整帧损坏与写入中断。
fn check_wal_frames(data: &[u8]) -> Result<(), RewalLogEntryRepoError> {
    let mut offset = 0;
    while offset < data.len() {
        let tail = &data[offset..];
        if tail.len() < FRAME_HEADER_LEN {
            return if b"EWAL".starts_with(&tail[..tail.len().min(4)]) || tail.starts_with(b"EWAL") {
                Ok(())
            } else {
                Err(RewalLogEntryRepoError::CorruptRecord(
                    "invalid frame header",
                ))
            };
        }
        if &tail[..4] != b"EWAL" {
            return Err(RewalLogEntryRepoError::CorruptRecord("invalid frame magic"));
        }
        if u16::from_le_bytes([tail[4], tail[5]]) != 2 {
            return Err(RewalLogEntryRepoError::CorruptRecord(
                "unsupported frame version",
            ));
        }
        let size = u32::from_le_bytes(
            tail[20..24]
                .try_into()
                .map_err(|_| RewalLogEntryRepoError::IncompleteTail)?,
        ) as usize;
        if size < 28 {
            return Err(RewalLogEntryRepoError::CorruptRecord("invalid frame size"));
        }
        if size > tail.len() {
            return Ok(());
        }
        let (_, _, frame_size) =
            rewal::encoding::decode_batch_header(data, offset).map_err(|_| {
                RewalLogEntryRepoError::CorruptRecord("invalid frame checksum or header")
            })?;
        offset += frame_size;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    static NEXT_PATH: AtomicU64 = AtomicU64::new(0);

    fn path() -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "entity-rewal-{}-{}.wal",
            std::process::id(),
            NEXT_PATH.fetch_add(1, Ordering::Relaxed)
        ))
    }

    fn entry(lsn: u64, payload: u64) -> LogEntry<u64> {
        LogEntrySequencer::from_metadata(
            lsn,
            lsn + 100,
            lsn,
            PartyId::new(crate::SYSTEM_USER_ID).unwrap(),
            payload,
        )
    }

    #[test]
    fn owned_payload_survives_sequencing_and_wal_replay() {
        #[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
        struct Payload {
            name: String,
            ids: Vec<u64>,
        }

        let mut sequencer = LogEntrySequencer::new(Some((7, 10)));
        let entry = sequencer
            .sequence(
                42,
                PartyId::new("alice").unwrap(),
                Payload {
                    name: "订单".into(),
                    ids: vec![3, 5],
                },
            )
            .unwrap();
        assert_eq!(entry.lsn(), 8);
        let derived = LogEntrySequencer::derive_at(
            &entry,
            2,
            Payload {
                name: "成交".into(),
                ids: vec![9],
            },
        );
        let bytes = bincode::serialize(&derived).unwrap();
        let decoded: LogEntry<Payload> = bincode::deserialize(&bytes).unwrap();
        assert_eq!(decoded, derived);
        assert_eq!(decoded.command_index(), 2);
        assert_eq!(decoded.into_payload().ids, [9]);

        let path = path();
        let metadata = *entry.metadata();
        let mut repo = RewalLogEntryRepo::open(&path).unwrap();
        repo.append(entry).unwrap();
        drop(repo);

        let repo = RewalLogEntryRepo::<Payload>::open(&path).unwrap();
        let (replayed, payload) = repo.read_from(8, 1).unwrap().pop().unwrap().into_parts();
        assert_eq!(replayed, metadata);
        assert_eq!(payload.name, "订单");
        assert_eq!(payload.ids, [3, 5]);
        drop(repo);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn empty_append_recovery_and_boundaries() {
        let path = path();
        let mut repo = RewalLogEntryRepo::<u64>::open(&path).unwrap();
        assert!(repo.read_from(0, 10).unwrap().is_empty());
        assert!(matches!(
            repo.append_batch(vec![]),
            Err(RewalLogEntryRepoError::EmptyBatch)
        ));
        repo.append_batch(vec![entry(4, 1), entry(8, 2)]).unwrap();
        assert!(matches!(
            repo.append(entry(8, 3)),
            Err(RewalLogEntryRepoError::LsnOrder { .. })
        ));
        assert!(matches!(
            repo.append_batch(vec![entry(10, 4), entry(9, 5)]),
            Err(RewalLogEntryRepoError::LsnOrder { .. })
        ));
        assert_eq!(repo.read_from(5, 1).unwrap(), vec![entry(8, 2)]);
        assert!(repo.read_from(0, 0).unwrap().is_empty());
        drop(repo);

        let mut repo = RewalLogEntryRepo::<u64>::open(&path).unwrap();
        assert_eq!(
            repo.read_from(0, 10).unwrap(),
            vec![entry(4, 1), entry(8, 2)]
        );
        repo.append(entry(12, 6)).unwrap();
        assert_eq!(repo.read_from(9, 10).unwrap(), vec![entry(12, 6)]);
        drop(repo);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn truncated_tail_is_recovered_but_corrupt_complete_frame_is_rejected() {
        let path = path();
        let mut repo = RewalLogEntryRepo::<u64>::open(&path).unwrap();
        repo.append(entry(1, 1)).unwrap();
        drop(repo);
        let mut bytes = fs::read(&path).unwrap();
        bytes.extend_from_slice(b"EWA");
        fs::write(&path, &bytes).unwrap();
        let repo = RewalLogEntryRepo::<u64>::open(&path).unwrap();
        assert_eq!(repo.read_from(0, 10).unwrap(), vec![entry(1, 1)]);
        drop(repo);
        let mut bytes = fs::read(&path).unwrap();
        bytes[30] ^= 1;
        fs::write(&path, bytes).unwrap();
        assert!(matches!(
            RewalLogEntryRepo::<u64>::open(&path),
            Err(RewalLogEntryRepoError::CorruptRecord(_))
        ));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn version_four_record_is_rejected() {
        let bytes = bincode::serialize(&StoredRecord {
            version: 4,
            lsn: 1,
            logical_ts: 2,
            request_id: 4,
            t: 0,
            p: 0,
            party_id: "alice".to_owned(),
            payload: "payload".to_owned(),
        })
        .unwrap();

        assert!(matches!(
            decode_record::<String>(&bytes),
            Err(RewalLogEntryRepoError::CorruptRecord(
                "unsupported record version"
            ))
        ));
    }
}
