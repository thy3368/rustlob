use crate::entity_v2::shard::{LogAttr, Shard};

/// 日志路由、时序与请求上下文组成的不可变技术值对象。
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct LogEntryMetadata {
    topic: u8,
    partition: u8,
    lsn: u64,
    command_index: u32,
    logical_ts: u64,
    request_id: u64,
    party_id: String,
}

impl LogEntryMetadata {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        topic: u8,
        partition: u8,
        lsn: u64,
        logical_ts: u64,
        request_id: u64,
        party_id: String,
    ) -> Self {
        Self::new_at(topic, partition, lsn, 0, logical_ts, request_id, party_id)
    }

    #[allow(clippy::too_many_arguments)]
    pub const fn new_at(
        topic: u8,
        partition: u8,
        lsn: u64,
        command_index: u32,
        logical_ts: u64,
        request_id: u64,
        party_id: String,
    ) -> Self {
        Self {
            topic,
            partition,
            lsn,
            command_index,
            logical_ts,
            request_id,
            party_id,
        }
    }

    pub const fn topic(&self) -> u8 {
        self.topic
    }

    pub const fn partition(&self) -> u8 {
        self.partition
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

    pub const fn request_id(&self) -> u64 {
        self.request_id
    }

    pub fn party_id(&self) -> &str {
        &self.party_id
    }
}

impl LogAttr for LogEntryMetadata {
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

impl Shard for LogEntryMetadata {
    fn topic(&self) -> u8 {
        self.topic
    }

    fn partition(&self) -> u8 {
        self.partition
    }

    fn party_id(&self) -> String {
        self.party_id.clone()
    }
}

/// 真正的时标对象，全序唯一，可回放；内存中的有序日志条目，携带完整负载。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry<P> {
    metadata: LogEntryMetadata,
    payload: P,
}

#[derive(serde::Serialize)]
struct FlatLogEntryRef<'a, P> {
    t: u8,
    p: u8,
    lsn: u64,
    command_index: u32,
    logical_ts: u64,
    request_id: u64,
    party_id: &'a str,
    payload: &'a P,
}

#[derive(serde::Deserialize)]
struct FlatLogEntry<P> {
    t: u8,
    p: u8,
    lsn: u64,
    #[serde(default)]
    command_index: u32,
    logical_ts: u64,
    request_id: u64,
    party_id: String,
    payload: P,
}

impl<P> serde::Serialize for LogEntry<P>
where
    P: serde::Serialize,
{
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        FlatLogEntryRef {
            t: self.topic(),
            p: self.partition(),
            lsn: self.lsn(),
            command_index: self.command_index(),
            logical_ts: self.logical_ts(),
            request_id: self.request_id(),
            party_id: self.party_id(),
            payload: &self.payload,
        }
        .serialize(serializer)
    }
}

impl<'de, P> serde::Deserialize<'de> for LogEntry<P>
where
    P: serde::Deserialize<'de>,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let flat = FlatLogEntry::deserialize(deserializer)?;
        Ok(Self {
            metadata: LogEntryMetadata::new_at(
                flat.t,
                flat.p,
                flat.lsn,
                flat.command_index,
                flat.logical_ts,
                flat.request_id,
                flat.party_id,
            ),
            payload: flat.payload,
        })
    }
}

impl<P> LogAttr for LogEntry<P> {
    fn lsn(&self) -> u64 {
        self.metadata.lsn()
    }

    fn command_index(&self) -> u32 {
        self.metadata.command_index()
    }

    fn logical_ts(&self) -> u64 {
        self.metadata.logical_ts()
    }
}

impl<P> Shard for LogEntry<P> {
    fn topic(&self) -> u8 {
        self.metadata.topic()
    }

    fn partition(&self) -> u8 {
        self.metadata.partition()
    }

    fn party_id(&self) -> String {
        self.metadata.party_id().to_owned()
    }
}

impl<P> std::ops::Deref for LogEntry<P> {
    type Target = P;

    fn deref(&self) -> &Self::Target {
        &self.payload
    }
}

impl<P> LogEntry<P> {
    pub(crate) const fn new(metadata: LogEntryMetadata, payload: P) -> Self {
        Self { metadata, payload }
    }

    pub const fn metadata(&self) -> &LogEntryMetadata {
        &self.metadata
    }

    pub const fn lsn(&self) -> u64 {
        self.metadata.lsn()
    }

    pub const fn command_index(&self) -> u32 {
        self.metadata.command_index()
    }

    pub const fn logical_ts(&self) -> u64 {
        self.metadata.logical_ts()
    }

    pub const fn request_id(&self) -> u64 {
        self.metadata.request_id()
    }

    pub fn party_id(&self) -> &str {
        self.metadata.party_id()
    }

    pub const fn topic(&self) -> u8 {
        self.metadata.topic()
    }

    pub const fn partition(&self) -> u8 {
        self.metadata.partition()
    }

    pub const fn payload(&self) -> &P {
        &self.payload
    }

    pub fn into_parts(self) -> (LogEntryMetadata, P) {
        (self.metadata, self.payload)
    }

    pub fn into_payload(self) -> P {
        self.payload
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Serialize)]
    struct LegacyFlatEntry<'a> {
        t: u8,
        p: u8,
        lsn: u64,
        command_index: u32,
        logical_ts: u64,
        request_id: u64,
        party_id: &'a str,
        payload: &'a str,
    }

    #[test]
    fn metadata_getters_and_traits_map_all_fields() {
        let metadata = LogEntryMetadata::new_at(1, 2, 3, 4, 5, 6, "alice".into());
        assert_eq!((metadata.topic(), metadata.partition()), (1, 2));
        assert_eq!((metadata.lsn(), metadata.command_index()), (3, 4));
        assert_eq!((metadata.logical_ts(), metadata.request_id()), (5, 6));
        assert_eq!(metadata.party_id(), "alice");
        assert_eq!(LogAttr::lsn(&metadata), 3);
        assert_eq!(Shard::party_id(&metadata), "alice");
    }

    #[test]
    fn bincode_layout_matches_legacy_flat_entry() {
        let entry = LogEntry::new(
            LogEntryMetadata::new_at(1, 2, 3, 4, 5, 6, "alice".into()),
            "payload",
        );
        let legacy = LegacyFlatEntry {
            t: 1,
            p: 2,
            lsn: 3,
            command_index: 4,
            logical_ts: 5,
            request_id: 6,
            party_id: "alice",
            payload: "payload",
        };
        assert_eq!(
            bincode::serialize(&entry).unwrap(),
            bincode::serialize(&legacy).unwrap()
        );
    }
}
