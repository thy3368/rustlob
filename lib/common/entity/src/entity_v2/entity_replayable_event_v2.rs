use std::fmt;

use bumpalo::Bump;
use bumpalo::collections::Vec as BumpVec;
use serde::de::{
    DeserializeSeed, Deserializer, Error as _, IgnoredAny, MapAccess, SeqAccess, Visitor,
};
use serde::{Deserialize, Serialize};
use serde_big_array::BigArray;
use thiserror::Error;

/// 实体变更类型，编码时使用稳定的数字标签。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EntityChangeTypeV2 {
    Created,
    Updated,
    Deleted,
}

impl EntityChangeTypeV2 {
    #[inline]
    pub const fn as_tag(self) -> u8 {
        match self {
            Self::Created => 0,
            Self::Updated => 1,
            Self::Deleted => 2,
        }
    }
}

/// 字段名与新旧值按字节截断，剩余部分补零。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ReplayFieldChangeV2 {
    pub field_name: [u8; 32],
    #[serde(with = "BigArray")]
    pub old_value: [u8; 64],
    pub old_value_len: u16,
    #[serde(with = "BigArray")]
    pub new_value: [u8; 64],
    pub new_value_len: u16,
    pub field_type: u8,
}

impl ReplayFieldChangeV2 {
    #[inline]
    pub fn new(field_name: [u8; 32], old_value: &[u8], new_value: &[u8], field_type: u8) -> Self {
        let mut old_buffer = [0u8; 64];
        let mut new_buffer = [0u8; 64];

        let old_value_len = old_value.len().min(old_buffer.len());
        let new_value_len = new_value.len().min(new_buffer.len());

        if let Some(dst) = old_buffer.get_mut(..old_value_len) {
            if let Some(src) = old_value.get(..old_value_len) {
                dst.copy_from_slice(src);
            }
        }
        if let Some(dst) = new_buffer.get_mut(..new_value_len) {
            if let Some(src) = new_value.get(..new_value_len) {
                dst.copy_from_slice(src);
            }
        }

        Self {
            field_name,
            old_value: old_buffer,
            old_value_len: old_value_len as u16,
            new_value: new_buffer,
            new_value_len: new_value_len as u16,
            field_type,
        }
    }

    #[inline]
    pub fn field_name_from_str(value: &str) -> [u8; 32] {
        let mut field_name = [0u8; 32];
        let bytes = value.as_bytes();
        let len = bytes.len().min(field_name.len());
        if let Some(dst) = field_name.get_mut(..len) {
            if let Some(src) = bytes.get(..len) {
                dst.copy_from_slice(src);
            }
        }
        field_name
    }

    #[inline]
    pub fn field_name_as_str(&self) -> Result<&str, std::str::Utf8Error> {
        let end = self
            .field_name
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(self.field_name.len());
        std::str::from_utf8(self.field_name.get(..end).unwrap_or(&[]))
    }

    #[inline]
    pub fn old_value_bytes(&self) -> &[u8] {
        self.old_value
            .get(..self.old_value_len as usize)
            .unwrap_or(&[])
    }

    #[inline]
    pub fn new_value_bytes(&self) -> &[u8] {
        self.new_value
            .get(..self.new_value_len as usize)
            .unwrap_or(&[])
    }
}

/// 字段存储由调用方提供。所有事件释放后才可重置 arena。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReplayableDomainEventV2<'a> {
    /// 实体类型内稳定、非零的领域事件类型码；`0` 保留给非 FSM 事件。
    pub domain_event_type: u8,
    ///topic
    pub t: u8,
    ///partition
    pub p: u8,
    /// 全局单调递增的序列号 来自command
    /// 这是"全序"的唯一依据
    pub lsn: u64,
    /// 同一 command 内的确定性事件序号。
    pub command_index: u32,
    pub entity_id: u64,
    pub entity_type: u8,

    pub previous_lsn: u64,
    /// 前驱事件在其 command 内的序号。
    pub previous_command_index: u32,
    /// 逻辑时间戳（由定序器分配，非物理时钟）来自command
    /// 用于替代 NTP/PTP，作为系统的逻辑时间
    pub logical_ts: u64,

    pub change_type: u8,
    pub field_changes: BumpVec<'a, ReplayFieldChangeV2>,
}

/// Error raised when a replay event field cannot be read as the requested type.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ReplayEventFieldParseErrorV2 {
    /// The replay event did not contain the required field.
    #[error("replay event is missing field `{0}`")]
    MissingField(&'static str),
    /// The replay event field bytes are not valid UTF-8.
    #[error("replay event field `{field}` is not valid UTF-8")]
    InvalidUtf8 { field: &'static str },
    /// The replay event field text cannot be parsed as the expected number type.
    #[error("replay event field `{field}` is not a valid {expected}: {value}")]
    InvalidNumber {
        field: &'static str,
        expected: &'static str,
        value: String,
    },
}

impl<'a> ReplayableDomainEventV2<'a> {
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn new_in(
        arena: &'a Bump,
        capacity: usize,
        timestamp: u64,
        previous_lsn: u64,
        lsn: u64,
        entity_id: u64,
        entity_type: u8,
        change_type: u8,
    ) -> Self {
        Self::new_with_topic_in(
            arena,
            capacity,
            0,
            0,
            timestamp,
            previous_lsn,
            lsn,
            entity_id,
            entity_type,
            change_type,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_with_topic_in(
        arena: &'a Bump,
        capacity: usize,
        t: u8,
        p: u8,
        timestamp: u64,
        previous_lsn: u64,
        lsn: u64,
        entity_id: u64,
        entity_type: u8,
        change_type: u8,
    ) -> Self {
        Self::new_at_in(
            arena,
            capacity,
            t,
            p,
            timestamp,
            previous_lsn,
            0,
            lsn,
            0,
            entity_id,
            entity_type,
            change_type,
        )
    }
    /// 使用显式日志序号与 command 内序号构造 replay event。
    #[allow(clippy::too_many_arguments)]
    pub fn new_at_in(
        arena: &'a Bump,
        capacity: usize,
        t: u8,
        p: u8,
        timestamp: u64,
        previous_lsn: u64,
        previous_command_index: u32,
        lsn: u64,
        command_index: u32,
        entity_id: u64,
        entity_type: u8,
        change_type: u8,
    ) -> Self {
        Self {
            domain_event_type: 0,
            t,
            p,
            lsn,
            command_index,
            entity_id,
            entity_type,
            previous_lsn,
            previous_command_index,
            logical_ts: timestamp,
            change_type,
            field_changes: BumpVec::with_capacity_in(capacity, arena),
        }
    }

    #[inline]
    pub fn new_created_in(
        arena: &'a Bump,
        capacity: usize,
        timestamp: u64,
        entity_id: u64,
        entity_type: u8,
    ) -> Self {
        Self::new_in(
            arena,
            capacity,
            timestamp,
            0,
            0,
            entity_id,
            entity_type,
            EntityChangeTypeV2::Created.as_tag(),
        )
    }

    #[inline]
    pub fn new_updated_in(
        arena: &'a Bump,
        capacity: usize,
        timestamp: u64,
        previous_lsn: u64,
        lsn: u64,
        entity_id: u64,
        entity_type: u8,
    ) -> Self {
        Self::new_in(
            arena,
            capacity,
            timestamp,
            previous_lsn,
            lsn,
            entity_id,
            entity_type,
            EntityChangeTypeV2::Updated.as_tag(),
        )
    }

    #[inline]
    pub fn new_deleted_in(
        arena: &'a Bump,
        capacity: usize,
        timestamp: u64,
        previous_lsn: u64,
        lsn: u64,
        entity_id: u64,
        entity_type: u8,
    ) -> Self {
        Self::new_in(
            arena,
            capacity,
            timestamp,
            previous_lsn,
            lsn,
            entity_id,
            entity_type,
            EntityChangeTypeV2::Deleted.as_tag(),
        )
    }

    #[inline]
    pub fn add_field_change(&mut self, field_change: ReplayFieldChangeV2) {
        self.field_changes.push(field_change);
    }

    #[inline]
    pub fn field_value(&self, field: &str) -> Option<&[u8]> {
        let key = field.as_bytes();
        // 存储名在首个 NUL 结束。查询串本身必须完整匹配，不能被截断。
        if key.contains(&0) {
            return None;
        }
        self.field_changes.iter().find_map(|change| {
            let rest = change.field_name.strip_prefix(key)?;
            matches!(rest.first(), None | Some(0)).then(|| change.new_value_bytes())
        })
    }

    /// 借用首个同名字段的新值，成功路径不分配。
    #[inline]
    pub fn required_str_field(
        &self,
        field: &'static str,
    ) -> Result<&str, ReplayEventFieldParseErrorV2> {
        let value = self
            .field_value(field)
            .ok_or(ReplayEventFieldParseErrorV2::MissingField(field))?;
        let value = std::str::from_utf8(value)
            .map_err(|_| ReplayEventFieldParseErrorV2::InvalidUtf8 { field })?;
        Ok(value)
    }
    pub fn required_string_field(
        &self,
        field: &'static str,
    ) -> Result<String, ReplayEventFieldParseErrorV2> {
        self.required_str_field(field).map(str::to_owned)
    }

    #[inline]
    pub fn required_u32_field(
        &self,
        field: &'static str,
    ) -> Result<u32, ReplayEventFieldParseErrorV2> {
        let value = self.required_str_field(field)?;
        value
            .parse::<u32>()
            .map_err(|_| ReplayEventFieldParseErrorV2::InvalidNumber {
                field,
                expected: "u32",
                value: value.to_owned(),
            })
    }

    #[inline]
    pub fn required_u64_field(
        &self,
        field: &'static str,
    ) -> Result<u64, ReplayEventFieldParseErrorV2> {
        let value = self.required_str_field(field)?;
        value
            .parse::<u64>()
            .map_err(|_| ReplayEventFieldParseErrorV2::InvalidNumber {
                field,
                expected: "u64",
                value: value.to_owned(),
            })
    }

    #[inline]
    pub fn is_created(&self) -> bool {
        self.change_type == EntityChangeTypeV2::Created.as_tag()
    }

    #[inline]
    pub fn is_updated(&self) -> bool {
        self.change_type == EntityChangeTypeV2::Updated.as_tag()
    }

    #[inline]
    pub fn is_deleted(&self) -> bool {
        self.change_type == EntityChangeTypeV2::Deleted.as_tag()
    }

    #[inline]
    pub fn verify_version(&self, expected_version: u64) -> bool {
        self.previous_lsn == expected_version
    }

    #[inline]
    pub fn field_change_count(&self) -> usize {
        self.field_changes.len()
    }

    /// 直接将字段解码到指定 arena，支持按位置或名称编码的结构体。
    pub fn deserialize_in<'de, D: Deserializer<'de>>(
        arena: &'a Bump,
        deserializer: D,
    ) -> Result<Self, D::Error> {
        deserializer.deserialize_struct("ReplayableDomainEventV2", FIELDS, EventVisitor(arena))
    }
}

struct ChangesSeed<'a>(&'a Bump);

impl<'a, 'de> DeserializeSeed<'de> for ChangesSeed<'a> {
    type Value = BumpVec<'a, ReplayFieldChangeV2>;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
        d.deserialize_seq(self)
    }
}

impl<'a, 'de> Visitor<'de> for ChangesSeed<'a> {
    type Value = BumpVec<'a, ReplayFieldChangeV2>;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a sequence of field changes")
    }
    fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<Self::Value, S::Error> {
        // 限制未经验证的长度提示，只影响预分配，不限制实际字段数。
        let capacity = seq.size_hint().unwrap_or(0).min(256);
        let mut changes = BumpVec::with_capacity_in(capacity, self.0);
        while let Some(change) = seq.next_element()? {
            changes.push(change);
        }
        Ok(changes)
    }
}

struct EventVisitor<'a>(&'a Bump);

// 两种解码路径共用标量字段顺序，末尾的字段列表单独传入 arena。
macro_rules! event_visitor {
    ($($name:ident => $variant:ident),+ $(,)?) => {
        const FIELDS: &[&str] = &[$(stringify!($name),)+ "field_changes"];

        #[derive(Deserialize)]
        #[serde(field_identifier, rename_all = "snake_case")]
        enum EventKey {
            $($variant,)+
            FieldChanges,
            #[serde(other)]
            Unknown,
        }

        impl<'a, 'de> Visitor<'de> for EventVisitor<'a> {
            type Value = ReplayableDomainEventV2<'a>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a replay event")
            }

            fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<Self::Value, S::Error> {
                Ok(ReplayableDomainEventV2 {
                    $($name: seq.next_element()?
                        .ok_or_else(|| S::Error::missing_field(stringify!($name)))?,)+
                    field_changes: seq.next_element_seed(ChangesSeed(self.0))?
                        .ok_or_else(|| S::Error::missing_field("field_changes"))?,
                })
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                $(let mut $name = None;)+
                let mut field_changes = None;
                while let Some(key) = map.next_key::<EventKey>()? {
                    match key {
                        $(EventKey::$variant => {
                            if $name.is_some() {
                                return Err(M::Error::duplicate_field(stringify!($name)));
                            }
                            $name = Some(map.next_value()?);
                        })+
                        EventKey::FieldChanges => {
                            if field_changes.is_some() {
                                return Err(M::Error::duplicate_field("field_changes"));
                            }
                            field_changes = Some(map.next_value_seed(ChangesSeed(self.0))?);
                        }
                        EventKey::Unknown => {
                            map.next_value::<IgnoredAny>()?;
                        }
                    }
                }
                Ok(ReplayableDomainEventV2 {
                    $($name: $name.ok_or_else(|| M::Error::missing_field(stringify!($name)))?,)+
                    field_changes: field_changes.ok_or_else(|| M::Error::missing_field("field_changes"))?,
                })
            }
        }
    };
}

event_visitor! {
    domain_event_type => DomainEventType,
    t => T,
    p => P,
    lsn => Lsn,
    command_index => CommandIndex,
    entity_id => EntityId,
    entity_type => EntityType,
    previous_lsn => PreviousLsn,
    previous_command_index => PreviousCommandIndex,
    logical_ts => LogicalTs,
    change_type => ChangeType,
}
