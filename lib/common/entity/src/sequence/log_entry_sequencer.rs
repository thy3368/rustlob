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
    pub fn from_metadata<P: Copy>(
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
    pub fn from_metadata_at<P: Copy>(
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
    pub fn from_metadata_with_topic<P: Copy>(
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
    pub fn from_metadata_with_topic_at<P: Copy>(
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
    pub const fn from_entry_metadata<P: Copy>(
        metadata: LogEntryMetadata,
        payload: P,
    ) -> LogEntry<P> {
        LogEntry::new(metadata, payload)
    }

    /// 为子命令复用父日志的元数据，不分配新的序号。
    pub fn derive<P: Copy, Q: Copy>(parent: &LogEntry<P>, payload: Q) -> LogEntry<Q> {
        Self::from_entry_metadata(*parent.metadata(), payload)
    }

    /// 为流水线子命令复用父日志元数据，并显式设置同一 LSN 内序号。
    pub fn derive_at<P: Copy, Q: Copy>(
        parent: &LogEntry<P>,
        command_index: u32,
        payload: Q,
    ) -> LogEntry<Q> {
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
    pub fn sequence<P: Copy>(
        &mut self,
        request_id: u64,
        party_id: PartyId,
        payload: P,
    ) -> Result<LogEntry<P>, LogEntrySequenceError> {
        self.sequence_at(SystemTime::now(), request_id, party_id, payload)
    }

    fn sequence_at<P: Copy>(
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

