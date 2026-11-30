use crate::entity_v2::shard::{LogAttr, Shard};

/// 真正的时标对象，全序唯一，可回放；内存中的有序日志条目，携带完整负载。
///
/// 当前类型不定义持久化或传输格式；日志成为唯一真相源取决于后续写入链路。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LogEntry<P> {
    ///topic
    t: u8,
    ///partition
    p: u8,
    /// 全局单调递增的序列号，是全序的依据---重要。
    lsn: u64,
    /// 同一 LSN 内流水线子命令的稳定序号。
    #[serde(default)]
    pub(crate) command_index: u32,
    /// 由定序器分配的逻辑时间戳。
    logical_ts: u64,
    /// 用于幂等去重的客户端标识。
    client_id: u64,
    /// 在客户端标识内唯一的请求序号。
    request_id: u64,
    /// 发起该业务命令的原始用户标识。
    party_id: String,
    /// 完整的业务命令或其他日志负载。
    payload: P,
}

impl<P> LogAttr for LogEntry<P> {
    fn lsn(&self) -> u64 {
        self.lsn
    }
    fn command_index(&self) -> u32 {
        self.command_index
    }
    fn logical_ts(&self) -> u64 {
        self.logical_ts
    }
}

impl<P> Shard for LogEntry<P> {
    fn topic(&self) -> u8 {
        self.t
    }
    fn partition(&self) -> u8 {
        self.p
    }

    fn party_id(&self) -> String {
        self.party_id.clone()
    }
}

impl<P> std::ops::Deref for LogEntry<P> {
    type Target = P;

    fn deref(&self) -> &Self::Target {
        &self.payload
    }
}

impl<P> LogEntry<P> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new_with_topic(
        t: u8,
        p: u8,
        lsn: u64,
        logical_ts: u64,
        client_id: u64,
        request_id: u64,
        party_id: String,
        payload: P,
    ) -> Self {
        Self {
            t,
            p,
            lsn,
            command_index: 0,
            logical_ts,
            client_id,
            request_id,
            party_id,
            payload,
        }
    }
    pub(crate) fn new(
        lsn: u64,
        logical_ts: u64,
        client_id: u64,
        request_id: u64,
        party_id: String,
        payload: P,
    ) -> Self {
        Self {
            t: 0,
            p: 0,
            lsn,
            command_index: 0,
            logical_ts,
            client_id,
            request_id,
            party_id,
            payload,
        }
    }

    pub const fn lsn(&self) -> u64 {
        self.lsn
    }
    pub const fn command_index(&self) -> u32 {
        self.command_index
    }
    pub const fn logical_ts(&self) -> u64 {
        self.logical_ts
    }
    pub const fn client_id(&self) -> u64 {
        self.client_id
    }
    pub const fn request_id(&self) -> u64 {
        self.request_id
    }
    pub fn party_id(&self) -> &str {
        &self.party_id
    }
    pub const fn topic(&self) -> u8 {
        self.t
    }
    pub const fn partition(&self) -> u8 {
        self.p
    }
    pub const fn payload(&self) -> &P {
        &self.payload
    }
    pub fn into_payload(self) -> P {
        self.payload
    }
}
