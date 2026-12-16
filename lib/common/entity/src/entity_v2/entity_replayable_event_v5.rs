//! V5 仅使用原生 rkyv 归档。写入端构造事件，持久化 encode 返回的整段字节。
//! 读取端保留缓冲区对齐，通过 view 校验一次后直接借用字段。
use ReplayErrorV5 as Error;
use ReplayFieldTypeV5 as Kind;
use rkyv::util::AlignedVec;
use rkyv::{Archive, Serialize};

use crate::EntityChangeTypeV2;

const FORMAT: [u8; 4] = *b"REV5";
type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum ReplayErrorV5 {
    #[error("V5 归档错误: {0}")]
    Archive(#[from] rkyv::rancor::Error),
    #[error("非 V5 归档")]
    InvalidMagic,
    #[error("无效事件类型")]
    InvalidChange,
    #[error("字段 ID 不能为零")]
    InvalidId,
    #[error("缺少字段 {0}")]
    MissingField(u16),
    #[error("字段 {0} 没有新值")]
    NullValue(u16),
    #[error("字段 {id} 类型应为 {expected:?}，实际为 {actual:?}")]
    TypeMismatch {
        id: u16,
        expected: Kind,
        actual: Kind,
    },
    #[error("索引容量不足")]
    IndexCapacity,
}

#[derive(Archive, Serialize, Debug)]
pub struct ReplayFieldChangeV5 {
    id: u16,
    pub values: ReplayValuesV5,
}

pub type ReplayFieldRefV5<'a> = &'a ArchivedReplayFieldChangeV5;
pub type ReplayableDomainEventViewV5<'a> = &'a ArchivedReplayableDomainEventV5;

// 每种类型只声明一次，旧值和新值共享类型，即便两者均为空也保留类型。
macro_rules! fields {
    ($($variant:ident, $owned:ty, $read:ty, $add:ident, $pair:ident, $required:ident, $convert:expr;)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum ReplayFieldTypeV5 { $($variant,)* }

        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum ReplayValueRefV5<'a> { $($variant(&'a rkyv::Archived<$owned>),)* }

        #[derive(Archive, Serialize, Debug)]
        pub enum ReplayValuesV5 {
            $($variant(Option<$owned>, Option<$owned>),)*
        }

        impl ReplayableDomainEventV5 {
            $(pub fn $add(&mut self, id:u16, old:Option<$read>, new:Option<$read>) -> Result<()> {
                if id == 0 { return Err(Error::InvalidId); }
                self.fields.push(ReplayFieldChangeV5 {
                    id, values: ReplayValuesV5::$variant(old.map(Into::into), new.map(Into::into))
                });
                Ok(())
            })*
        }

        impl ArchivedReplayFieldChangeV5 {
            pub fn field_id(&self) -> u16 { self.id.to_native() }
            pub fn field_type(&self) -> Kind {
                match &self.values { $(ArchivedReplayValuesV5::$variant(..) => Kind::$variant,)* }
            }
            pub fn has_old(&self) -> bool {
                match &self.values { $(ArchivedReplayValuesV5::$variant(old, _) => old.is_some(),)* }
            }
            pub fn has_new(&self) -> bool {
                match &self.values { $(ArchivedReplayValuesV5::$variant(_, new) => new.is_some(),)* }
            }
            pub fn old_value(&self) -> Option<ReplayValueRefV5<'_>> {
                match &self.values {
                    $(ArchivedReplayValuesV5::$variant(old, _) => old.as_ref().map(ReplayValueRefV5::$variant),)*
                }
            }
            pub fn new_value(&self) -> Option<ReplayValueRefV5<'_>> {
                match &self.values {
                    $(ArchivedReplayValuesV5::$variant(_, new) => new.as_ref().map(ReplayValueRefV5::$variant),)*
                }
            }
            $(pub fn $pair(&self) -> Result<(Option<$read>, Option<$read>)> {
                match &self.values {
                    ArchivedReplayValuesV5::$variant(old,new) =>
                        Ok((old.as_ref().map($convert), new.as_ref().map($convert))),
                    _ => Err(Error::TypeMismatch { id:self.field_id(), expected:Kind::$variant, actual:self.field_type() })
                }
            })*
        }

        impl ArchivedReplayableDomainEventV5 {
            $(pub fn $required(&self, id:u16) -> Result<$read> {
                self.field(id).ok_or(Error::MissingField(id))?.$pair()?.1.ok_or(Error::NullValue(id))
            })*
        }
    };
}

fields! {
    Bool, bool, bool, add_bool, bool_values, required_bool_field, |v| *v;
    U32, u32, u32, add_u32, u32_values, required_u32_field, |v| v.to_native();
    U64, u64, u64, add_u64, u64_values, required_u64_field, |v| v.to_native();
    I32, i32, i32, add_i32, i32_values, required_i32_field, |v| v.to_native();
    I64, i64, i64, add_i64, i64_values, required_i64_field, |v| v.to_native();
    U128, u128, u128, add_u128, u128_values, required_u128_field, |v| v.to_native();
    I128, i128, i128, add_i128, i128_values, required_i128_field, |v| v.to_native();
    Str, String, &str, add_str, str_values, required_str_field, |v| v.as_str();
    Bytes, Vec<u8>, &[u8], add_bytes, bytes_values, required_bytes_field, |v| v.as_slice();
}

#[derive(Debug, Archive, Serialize)]
pub struct ReplayableDomainEventV5 {
    format: [u8; 4],
    pub domain_event_type: u8,
    pub t: u8,
    pub p: u8,
    pub lsn: u64,
    pub command_index: u32,
    pub entity_id: u64,
    pub entity_type: u8,
    pub previous_lsn: u64,
    pub previous_command_index: u32,
    pub logical_ts: u64,
    pub change_type: u8,
    fields: Vec<ReplayFieldChangeV5>,
}

impl ReplayableDomainEventV5 {
    pub fn new(
        field_capacity: usize,
        change: EntityChangeTypeV2,
        logical_ts: u64,
        entity_id: u64,
        entity_type: u8,
    ) -> Self {
        Self {
            format: FORMAT,
            domain_event_type: 0,
            t: 0,
            p: 0,
            lsn: 0,
            command_index: 0,
            entity_id,
            entity_type,
            previous_lsn: 0,
            previous_command_index: 0,
            logical_ts,
            change_type: change.as_tag(),
            fields: Vec::with_capacity(field_capacity),
        }
    }

    pub fn encode(&self) -> Result<AlignedVec> {
        let mut out = AlignedVec::new();
        self.encode_into(&mut out)?;
        Ok(out)
    }

    pub fn encode_into(&self, out: &mut AlignedVec) -> Result<usize> {
        if self.change_type > 2 {
            return Err(Error::InvalidChange);
        }
        out.clear();
        rkyv::api::high::to_bytes_in::<_, rkyv::rancor::Error>(self, &mut *out)?;
        Ok(out.len())
    }

    /// 结构校验包含枚举、相对指针和 UTF-8，再检查事件及字段的业务约束。
    pub fn view(input: &[u8]) -> Result<ReplayableDomainEventViewV5<'_>> {
        let event = rkyv::access::<ArchivedReplayableDomainEventV5, rkyv::rancor::Error>(input)?;
        if event.format != FORMAT {
            return Err(Error::InvalidMagic);
        }
        if event.change_type > 2 {
            return Err(Error::InvalidChange);
        }
        if event.iter().any(|f| f.field_id() == 0) {
            return Err(Error::InvalidId);
        }
        Ok(event)
    }
}

impl ArchivedReplayableDomainEventV5 {
    pub fn is_created(&self) -> bool {
        self.change_type == EntityChangeTypeV2::Created.as_tag()
    }
    pub fn is_updated(&self) -> bool {
        self.change_type == EntityChangeTypeV2::Updated.as_tag()
    }
    pub fn is_deleted(&self) -> bool {
        self.change_type == EntityChangeTypeV2::Deleted.as_tag()
    }
    pub fn verify_version(&self, expected: u64) -> bool {
        self.previous_lsn.to_native() == expected
    }
    pub fn field_change_count(&self) -> usize {
        self.fields.len()
    }
    pub fn field_changes(&self) -> &[ArchivedReplayFieldChangeV5] {
        self.fields.as_slice()
    }
    pub fn iter(&self) -> std::slice::Iter<'_, ArchivedReplayFieldChangeV5> {
        self.fields.iter()
    }
    pub fn iter_old(
        &self,
    ) -> impl ExactSizeIterator<Item = (ReplayFieldRefV5<'_>, Option<ReplayValueRefV5<'_>>)>
    + DoubleEndedIterator {
        self.iter().map(|field| (field, field.old_value()))
    }
    pub fn iter_new(
        &self,
    ) -> impl ExactSizeIterator<Item = (ReplayFieldRefV5<'_>, Option<ReplayValueRefV5<'_>>)>
    + DoubleEndedIterator {
        self.iter().map(|field| (field, field.new_value()))
    }
    /// 重复 ID 保留写入顺序，查询返回首次命中。
    pub fn field(&self, id: u16) -> Option<ReplayFieldRefV5<'_>> {
        self.iter().find(|f| f.field_id() == id)
    }
    pub fn index_in<'a>(&'a self, positions: &'a mut [u32]) -> Result<ReplayIndexV5<'a>> {
        positions.fill(u32::MAX);
        for (i, f) in self.iter().enumerate() {
            let slot = positions
                .get_mut(usize::from(f.field_id()))
                .ok_or(Error::IndexCapacity)?;
            if *slot == u32::MAX {
                *slot = u32::try_from(i).map_err(|_| Error::IndexCapacity)?;
            }
        }
        Ok(ReplayIndexV5 {
            positions,
            fields: self.field_changes(),
        })
    }
}

pub struct ReplayIndexV5<'a> {
    positions: &'a [u32],
    fields: &'a [ArchivedReplayFieldChangeV5],
}
impl ReplayIndexV5<'_> {
    pub fn field(&self, id: u16) -> Option<ReplayFieldRefV5<'_>> {
        self.fields
            .get(*self.positions.get(usize::from(id))? as usize)
    }
}
