use std::time::{SystemTime, UNIX_EPOCH};

use crate::{LogEntry, LogEntryMetadata, PartyId};

pub const SYSTEM_USER_ID: &str = "system";

/// 为日志条目分配序号或时间戳失败时返回的错误。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogEntrySequenceError {
    /// 系统时钟早于 Unix epoch。
    ClockBeforeUnixEpoch,
    /// Unix 纳秒时间戳无法表示为 `u64`。
    LogicalTimestampOverflow,
    /// LSN 已达到 `u64` 上限，无法继续分配。
    LsnOverflow,
}

impl std::fmt::Display for LogEntrySequenceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ClockBeforeUnixEpoch => f.write_str("system clock is before Unix epoch"),
            Self::LogicalTimestampOverflow => f.write_str("logical timestamp overflow"),
            Self::LsnOverflow => f.write_str("LSN overflow"),
        }
    }
}

impl std::error::Error for LogEntrySequenceError {}

/// 由单线程调用方持有的日志条目定序器。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntrySequencer {
    ///topic
    t: u8,
    ///partition
    p: u8,
    next_lsn: u64,
    last_logical_ts: u64,
}

impl LogEntrySequencer {
    /// 创建带固定 topic/partition 上下文的定序器。
    pub const fn with_topic_partition(t: u8, p: u8, last_committed: Option<(u64, u64)>) -> Self {
        let (next_lsn, last_logical_ts) = match last_committed {
            Some((lsn, ts)) => (lsn, ts),
            None => (0, 0),
        };
        Self {
            t,
            p,
            next_lsn,
            last_logical_ts,
        }
    }

    /// 使用已有权威元数据创建日志，不改变定序器检查点。
    pub fn from_metadata<P>(
        lsn: u64,
        logical_ts: u64,
        request_id: u64,
        party_id: PartyId,
        payload: P,
    ) -> LogEntry<P> {
        Self::from_entry_metadata(
            LogEntryMetadata::new(0, 0, lsn, logical_ts, request_id, party_id),
            payload,
        )
    }

    /// 使用已有权威元数据及同一 LSN 内序号创建日志。
    #[allow(clippy::too_many_arguments)]
    pub fn from_metadata_at<P>(
        lsn: u64,
        command_index: u32,
        logical_ts: u64,
        request_id: u64,
        party_id: PartyId,
        payload: P,
    ) -> LogEntry<P> {
        Self::from_entry_metadata(
            LogEntryMetadata::new_at(0, 0, lsn, command_index, logical_ts, request_id, party_id),
            payload,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn from_metadata_with_topic<P>(
        t: u8,
        p: u8,
        lsn: u64,
        logical_ts: u64,
        request_id: u64,
        party_id: PartyId,
        payload: P,
    ) -> LogEntry<P> {
        Self::from_entry_metadata(
            LogEntryMetadata::new(t, p, lsn, logical_ts, request_id, party_id),
            payload,
        )
    }

    /// 使用已有权威路由元数据及同一 LSN 内序号创建日志。
    #[allow(clippy::too_many_arguments)]
    pub fn from_metadata_with_topic_at<P>(
        t: u8,
        p: u8,
        lsn: u64,
        command_index: u32,
        logical_ts: u64,
        request_id: u64,
        party_id: PartyId,
        payload: P,
    ) -> LogEntry<P> {
        Self::from_entry_metadata(
            LogEntryMetadata::new_at(t, p, lsn, command_index, logical_ts, request_id, party_id),
            payload,
        )
    }

    /// 使用完整权威元数据创建日志，不改变定序器检查点。
    pub const fn from_entry_metadata<P>(metadata: LogEntryMetadata, payload: P) -> LogEntry<P> {
        LogEntry::new(metadata, payload)
    }

    /// 为子命令复用父日志的元数据，不分配新的序号。
    pub fn derive<P, Q>(parent: &LogEntry<P>, payload: Q) -> LogEntry<Q> {
        Self::from_entry_metadata(*parent.metadata(), payload)
    }

    /// 为流水线子命令复用父日志元数据，并显式设置同一 LSN 内序号。
    pub fn derive_at<P, Q>(parent: &LogEntry<P>, command_index: u32, payload: Q) -> LogEntry<Q> {
        Self::from_entry_metadata(
            LogEntryMetadata::new_at(
                parent.topic(),
                parent.partition(),
                parent.lsn(),
                command_index,
                parent.logical_ts(),
                parent.request_id(),
                parent.metadata().party_id_value(),
            ),
            payload,
        )
    }

    /// 从最后一个已提交日志恢复；没有历史日志时首个 LSN 为 `1`。
    pub const fn new(last_committed: Option<(u64, u64)>) -> Self {
        let (next_lsn, last_logical_ts) = match last_committed {
            Some((lsn, logical_ts)) => (lsn, logical_ts),
            None => (0, 0),
        };
        Self {
            t: 0,
            p: 0,
            next_lsn,
            last_logical_ts,
        }
    }

    /// 返回最后一次分配的检查点；尚未分配日志时返回 `None`。
    pub const fn last_committed(&self) -> Option<(u64, u64)> {
        if self.next_lsn == 0 {
            None
        } else {
            Some((self.next_lsn, self.last_logical_ts))
        }
    }

    pub const fn topic(&self) -> u8 {
        self.t
    }
    pub const fn partition(&self) -> u8 {
        self.p
    }

    /// 分配一个新的日志条目。
    pub fn sequence<P>(
        &mut self,
        request_id: u64,
        party_id: PartyId,
        payload: P,
    ) -> Result<LogEntry<P>, LogEntrySequenceError> {
        self.sequence_at(SystemTime::now(), request_id, party_id, payload)
    }

    fn sequence_at<P>(
        &mut self,
        now: SystemTime,
        request_id: u64,
        party_id: PartyId,
        payload: P,
    ) -> Result<LogEntry<P>, LogEntrySequenceError> {
        let unix_nanos = now
            .duration_since(UNIX_EPOCH)
            .map_err(|_| LogEntrySequenceError::ClockBeforeUnixEpoch)?
            .as_nanos();
        let now_ts = u64::try_from(unix_nanos)
            .map_err(|_| LogEntrySequenceError::LogicalTimestampOverflow)?;
        let logical_ts = now_ts.max(
            self.last_logical_ts
                .checked_add(1)
                .ok_or(LogEntrySequenceError::LogicalTimestampOverflow)?,
        );
        let lsn = self
            .next_lsn
            .checked_add(1)
            .ok_or(LogEntrySequenceError::LsnOverflow)?;

        self.next_lsn = lsn;
        self.last_logical_ts = logical_ts;
        Ok(Self::from_metadata(
            lsn, logical_ts, request_id, party_id, payload,
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn at(nanos: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_nanos(nanos)
    }

    fn party_id(value: &str) -> PartyId {
        PartyId::new(value).unwrap()
    }

    #[test]
    fn first_and_continuous_allocations_are_ordered() {
        let mut sequencer = LogEntrySequencer::new(None);
        let first = sequencer
            .sequence_at(at(10), 2, party_id("alice"), "a")
            .unwrap();
        let second = sequencer
            .sequence_at(at(10), 4, party_id("bob"), "b")
            .unwrap();
        assert_eq!((first.lsn(), first.logical_ts()), (1, 10));
        assert_eq!((second.lsn(), second.logical_ts()), (2, 11));
    }

    #[test]
    fn clock_stall_or_regression_still_advances_logical_time() {
        let mut sequencer = LogEntrySequencer::new(None);
        assert_eq!(
            sequencer
                .sequence_at(at(100), 0, party_id(SYSTEM_USER_ID), ())
                .unwrap()
                .logical_ts(),
            100
        );
        assert_eq!(
            sequencer
                .sequence_at(at(90), 1, party_id(SYSTEM_USER_ID), ())
                .unwrap()
                .logical_ts(),
            101
        );
    }

    #[test]
    fn recovers_from_last_committed_entry() {
        let mut sequencer = LogEntrySequencer::new(Some((41, 900)));
        let entry = sequencer
            .sequence_at(at(800), 1, party_id(SYSTEM_USER_ID), ())
            .unwrap();
        assert_eq!((entry.lsn(), entry.logical_ts()), (42, 901));
    }

    #[test]
    fn failures_do_not_change_state() {
        let mut sequencer = LogEntrySequencer::new(Some((7, 20)));
        assert_eq!(
            sequencer.sequence_at(
                UNIX_EPOCH - Duration::from_nanos(1),
                0,
                party_id(SYSTEM_USER_ID),
                ()
            ),
            Err(LogEntrySequenceError::ClockBeforeUnixEpoch)
        );
        assert_eq!(
            sequencer
                .sequence_at(at(21), 0, party_id(SYSTEM_USER_ID), ())
                .unwrap()
                .lsn(),
            8
        );
    }

    #[test]
    fn detects_timestamp_and_lsn_overflow() {
        let mut timestamp = LogEntrySequencer::new(Some((1, u64::MAX)));
        assert_eq!(
            timestamp.sequence_at(at(0), 0, party_id(SYSTEM_USER_ID), ()),
            Err(LogEntrySequenceError::LogicalTimestampOverflow)
        );
        let mut lsn = LogEntrySequencer::new(Some((u64::MAX, 0)));
        assert_eq!(
            lsn.sequence_at(at(0), 0, party_id(SYSTEM_USER_ID), ()),
            Err(LogEntrySequenceError::LsnOverflow)
        );
    }

    #[test]
    fn existing_metadata_and_derived_entries_do_not_advance_checkpoint() {
        let sequencer = LogEntrySequencer::new(Some((7, 20)));
        let parent = LogEntrySequencer::from_metadata(42, 123, 4, party_id("alice"), "parent");
        let child = LogEntrySequencer::derive(&parent, String::from("child"));
        assert_eq!(
            (child.lsn(), child.logical_ts(), child.request_id()),
            (42, 123, 4)
        );
        assert_eq!(child.into_payload(), "child");
        assert_eq!(parent.party_id(), "alice");
        assert_eq!(sequencer.last_committed(), Some((7, 20)));
    }

    #[test]
    fn explicit_command_index_and_derive_at_preserve_parent_metadata() {
        let parent = LogEntrySequencer::from_metadata_with_topic_at(
            8,
            6,
            42,
            3,
            123,
            5,
            party_id("alice"),
            "parent",
        );
        let child = LogEntrySequencer::derive_at(&parent, 9, "child");
        assert_eq!((parent.lsn(), parent.command_index()), (42, 3));
        assert_eq!((child.lsn(), child.command_index()), (42, 9));
        assert_eq!((child.topic(), child.partition()), (8, 6));
        assert_eq!((child.logical_ts(), child.request_id()), (123, 5));
        assert_eq!(child.party_id(), "alice");
    }

    #[test]
    fn complete_metadata_constructor_and_into_parts_preserve_context() {
        let metadata = LogEntryMetadata::new_at(8, 6, 42, 3, 123, 5, party_id("alice"));
        let entry = LogEntrySequencer::from_entry_metadata(metadata, String::from("x"));

        assert_eq!(entry.metadata(), &metadata);
        assert_eq!(entry.payload(), "x");

        let (actual_metadata, payload) = entry.into_parts();
        assert_eq!(actual_metadata, metadata);
        assert_eq!(payload, "x");
    }

    #[test]
    fn serde_defaults_missing_command_index_and_round_trips_explicit_index() {
        let without_command_index = r#"{"t":1,"p":2,"lsn":3,"logical_ts":4,"request_id":6,"party_id":"alice","payload":"x"}"#;
        let decoded: LogEntry<String> = serde_json::from_str(without_command_index).unwrap();
        assert_eq!(decoded.command_index(), 0);

        let entry = LogEntrySequencer::from_metadata_with_topic_at(
            1,
            2,
            3,
            7,
            4,
            6,
            party_id("alice"),
            "x".to_owned(),
        );
        let round_trip: LogEntry<String> =
            serde_json::from_str(&serde_json::to_string(&entry).unwrap()).unwrap();
        assert_eq!(round_trip, entry);
        let serialized = serde_json::to_value(&entry).unwrap();
        assert_eq!(
            serialized,
            serde_json::json!({
                "t": 1,
                "p": 2,
                "lsn": 3,
                "command_index": 7,
                "logical_ts": 4,
                "request_id": 6,
                "party_id": "alice",
                "payload": "x"
            })
        );
        assert_eq!(serialized["request_id"], 6);
        assert!(serialized.get("client_id").is_none());
    }
}
