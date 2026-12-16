use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use thiserror::Error;

/// Example entity context 的业务参与方标识。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PartyId {
    bytes: [u8; Self::MAX_LEN],
    len: u8,
}

impl Default for PartyId {
    fn default() -> Self {
        Self {
            bytes: [0; Self::MAX_LEN],
            len: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum PartyIdError {
    #[error("party id is {length} bytes, exceeding the maximum of {max} bytes")]
    TooLong { length: usize, max: usize },
}

impl PartyId {
    pub const MAX_LEN: usize = 42;

    pub fn new(value: &str) -> Result<Self, PartyIdError> {
        let len = value.len();
        if len > Self::MAX_LEN {
            return Err(PartyIdError::TooLong {
                length: len,
                max: Self::MAX_LEN,
            });
        }

        let mut bytes = [0; Self::MAX_LEN];
        bytes[..len].copy_from_slice(value.as_bytes());
        Ok(Self {
            bytes,
            len: len as u8,
        })
    }

    pub fn as_str(&self) -> &str {
        // 仅能通过已验证 UTF-8 的 `str` 构造，且不暴露可变字节视图。
        unsafe { std::str::from_utf8_unchecked(&self.bytes[..usize::from(self.len)]) }
    }
}

impl From<u64> for PartyId {
    fn from(mut value: u64) -> Self {
        // 最长 20 位，直接写入内联缓冲，保留末尾零填充。
        let mut id = Self::default();
        loop {
            id.bytes[usize::from(id.len)] = b'0' + (value % 10) as u8;
            id.len += 1;
            value /= 10;
            if value == 0 {
                break;
            }
        }
        id.bytes[..usize::from(id.len)].reverse();
        id
    }
}

impl TryFrom<String> for PartyId {
    type Error = PartyIdError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(&value)
    }
}

impl TryFrom<&str> for PartyId {
    type Error = PartyIdError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl FromStr for PartyId {
    type Err = PartyIdError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::new(value)
    }
}

impl AsRef<str> for PartyId {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for PartyId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl Serialize for PartyId {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for PartyId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Self::new(&value).map_err(de::Error::custom)
    }
}

/// 日志路由、时序与请求上下文组成的不可变技术值对象。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct LogEntryMetadata {
    topic: u8,
    partition: u8,
    lsn: u64,
    command_index: u32,
    logical_ts: u64,
    request_id: u64,
    party_id: PartyId,
}

impl LogEntryMetadata {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        topic: u8,
        partition: u8,
        lsn: u64,
        logical_ts: u64,
        request_id: u64,
        party_id: PartyId,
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
        party_id: PartyId,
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
        self.party_id.as_str()
    }

    pub const fn party_id_value(&self) -> PartyId {
        self.party_id
    }
}

/// 真正的时标对象，全序唯一，可回放；内存中的有序日志条目，携带完整负载。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogEntry<P: Copy> {
    metadata: LogEntryMetadata,
    payload: P,
}

#[derive(serde::Serialize)]
struct FlatLogEntryRef<'a, P: Copy> {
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
struct FlatLogEntry<P: Copy> {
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
    P: Copy + serde::Serialize,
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
    P: Copy + serde::Deserialize<'de>,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let flat = FlatLogEntry::deserialize(deserializer)?;
        let party_id = PartyId::new(&flat.party_id).map_err(serde::de::Error::custom)?;
        Ok(Self {
            metadata: LogEntryMetadata::new_at(
                flat.t,
                flat.p,
                flat.lsn,
                flat.command_index,
                flat.logical_ts,
                flat.request_id,
                party_id,
            ),
            payload: flat.payload,
        })
    }
}

impl<P: Copy> std::ops::Deref for LogEntry<P> {
    type Target = P;

    fn deref(&self) -> &Self::Target {
        &self.payload
    }
}

impl<P: Copy> LogEntry<P> {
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

    fn party_id(value: &str) -> PartyId {
        PartyId::new(value).unwrap()
    }

    #[test]
    fn party_id_enforces_byte_limit_and_is_copy() {
        assert_eq!(party_id(&"a".repeat(42)).as_str(), "a".repeat(42));
        assert_eq!(
            PartyId::new(&"a".repeat(43)),
            Err(PartyIdError::TooLong {
                length: 43,
                max: 42
            })
        );
        assert!(PartyId::new(&"界".repeat(14)).is_ok());
        assert!(PartyId::new(&format!("{}a", "界".repeat(14))).is_err());
        let copied = party_id("alice");
        let copy = copied;
        assert_eq!(copy.as_str(), "alice");
        assert!(!std::mem::needs_drop::<PartyId>());
    }

    #[test]
    fn party_id_serde_preserves_string_wire_format() {
        let value = party_id("alice");
        assert_eq!(serde_json::to_string(&value).unwrap(), r#""alice""#);
        assert_eq!(
            serde_json::from_str::<PartyId>(r#""alice""#).unwrap(),
            value
        );
        assert!(serde_json::from_str::<PartyId>(&format!(r#""{}""#, "a".repeat(43))).is_err());
    }

    #[test]
    fn log_entry_bincode_matches_legacy_string_layout() {
        #[derive(serde::Serialize)]
        struct Legacy<'a> {
            t: u8,
            p: u8,
            lsn: u64,
            command_index: u32,
            logical_ts: u64,
            request_id: u64,
            party_id: &'a str,
            payload: &'a str,
        }

        let entry = LogEntry::new(
            LogEntryMetadata::new_at(1, 2, 3, 4, 5, 6, party_id("alice")),
            "payload",
        );
        let legacy = Legacy {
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
        assert_eq!(entry.party_id(), "alice");
    }

    #[test]
    fn log_entry_deserialization_rejects_overlong_party_id() {
        let json = format!(
            r#"{{"t":1,"p":2,"lsn":3,"command_index":0,"logical_ts":4,"request_id":5,"party_id":"{}","payload":null}}"#,
            "a".repeat(43)
        );
        assert!(serde_json::from_str::<LogEntry<()>>(&json).is_err());
    }
}
