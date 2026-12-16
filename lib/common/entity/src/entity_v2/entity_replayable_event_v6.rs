//! REV6 列式事件。预留足够的 Bump 空间，持久化时保存整个对齐的 rkyv 归档。
#![allow(clippy::too_many_arguments)]
use ReplayErrorV6 as Error;
use ReplayFieldTypeV6 as Kind;
use bumpalo::Bump;
use bumpalo::collections::Vec as BumpVec;
use rkyv::util::AlignedVec;

const OLD: u8 = 1;
const NEW: u8 = 2;
const MAGIC: [u8; 4] = *b"REV6";

#[derive(Debug, thiserror::Error)]
pub enum ReplayErrorV6 {
    #[error("rkyv 归档错误: {0}")]
    Archive(#[from] rkyv::rancor::Error),
    #[error("字段容量不足")]
    FieldCapacity,
    #[error("扩展数据容量不足")]
    PayloadCapacity,
    #[error("索引容量不足")]
    IndexCapacity,
    #[error("归档长度溢出")]
    Overflow,
    #[error("字段 ID 不能为零")]
    InvalidId,
    #[error("缺少字段 {0}")]
    MissingField(u16),
    #[error("字段 {0} 缺少新值")]
    NullValue(u16),
    #[error("字段 {id} 需要 {expected:?}，实际为 {actual:?}")]
    TypeMismatch {
        id: u16,
        expected: Kind,
        actual: Kind,
    },
    #[error("归档标识无效")]
    InvalidMagic,
    #[error("列长度不一致")]
    InvalidLength,
    #[error("事件类型无效")]
    InvalidChange,
    #[error("存在位无效")]
    InvalidFlags,
    #[error("字段值无效")]
    InvalidValue,
    #[error("扩展数据越界")]
    InvalidRange,
    #[error("字符串编码无效")]
    InvalidUtf8,
}
#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EntityChangeTypeV6 {
    Created,
    Updated,
    Deleted,
}
impl EntityChangeTypeV6 {
    pub const fn as_tag(self) -> u8 {
        self as u8
    }
}
fn check_change(tag: u8) -> Result<()> {
    if tag > EntityChangeTypeV6::Deleted.as_tag() {
        return Err(Error::InvalidChange);
    }
    Ok(())
}
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, rkyv::Archive, rkyv::Serialize)]
pub enum ReplayFieldTypeV6 {
    Bool = 1,
    U32 = 2,
    U64 = 3,
    I32 = 4,
    I64 = 5,
    U128 = 6,
    I128 = 7,
    Str = 8,
    Bytes = 9,
}
type Result<T> = std::result::Result<T, Error>;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, rkyv::Archive, rkyv::Serialize)]
pub struct FieldMetaV6 {
    pub field_id: u16,
    pub field_type: Kind,
    pub flags: u8,
}
const _: [(); 4] = [(); std::mem::size_of::<FieldMetaV6>()];

/// rkyv 归档使用的借用投影。它把 V6 的列复制到对齐归档缓冲区，读取时可直接借用。
#[derive(rkyv::Archive, rkyv::Serialize)]
pub struct ReplayableDomainEventArchiveV6<'a> {
    pub magic: [u8; 4],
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
    #[rkyv(with = rkyv::with::AsVec)]
    pub metadata: &'a [FieldMetaV6],
    #[rkyv(with = rkyv::with::AsVec)]
    pub old_values: &'a [u64],
    #[rkyv(with = rkyv::with::AsVec)]
    pub new_values: &'a [u64],
    #[rkyv(with = rkyv::with::AsVec)]
    pub payload: &'a [u8],
}
impl FieldMetaV6 {
    pub fn field_id(&self) -> u16 {
        self.field_id
    }
    pub fn field_type(&self) -> Kind {
        self.field_type
    }
    pub fn has_old(&self) -> bool {
        self.flags & OLD != 0
    }
    pub fn has_new(&self) -> bool {
        self.flags & NEW != 0
    }
}

#[derive(Debug)]
pub struct ReplayFieldsV6<'a> {
    metadata: BumpVec<'a, FieldMetaV6>,
    old_values: BumpVec<'a, u64>,
    new_values: BumpVec<'a, u64>,
    payload: BumpVec<'a, u8>,
    dense: bool,
}

fn reserve<T>(arena: &Bump, count: usize) -> Result<BumpVec<'_, T>> {
    let mut values = BumpVec::new_in(arena);
    values
        .try_reserve_exact(count)
        .map_err(|_| Error::FieldCapacity)?;
    Ok(values)
}
impl<'a> ReplayFieldsV6<'a> {
    fn new(arena: &'a Bump, count: usize, len: usize) -> Result<Self> {
        Ok(Self {
            old_values: reserve(arena, count)?,
            new_values: reserve(arena, count)?,
            metadata: reserve(arena, count)?,
            payload: reserve(arena, len).map_err(|_| Error::PayloadCapacity)?,
            dense: true,
        })
    }
    #[inline]
    fn append(&mut self, meta: FieldMetaV6, old: u64, new: u64) {
        self.metadata.push(meta);
        self.dense &= usize::from(meta.field_id) == self.metadata.len();
        self.old_values.push(old);
        self.new_values.push(new);
    }
}

const _: [(); 4] = [(); std::mem::size_of::<ArchivedFieldMetaV6>()];
impl From<&FieldMetaV6> for FieldMetaV6 {
    fn from(m: &FieldMetaV6) -> Self {
        *m
    }
}
impl From<&ArchivedFieldMetaV6> for FieldMetaV6 {
    fn from(m: &ArchivedFieldMetaV6) -> Self {
        use ArchivedReplayFieldTypeV6 as A;
        Self {
            field_id: m.field_id.to_native(),
            flags: m.flags,
            field_type: match m.field_type {
                A::Bool => Kind::Bool,
                A::U32 => Kind::U32,
                A::I32 => Kind::I32,
                A::U64 => Kind::U64,
                A::I64 => Kind::I64,
                A::U128 => Kind::U128,
                A::I128 => Kind::I128,
                A::Str => Kind::Str,
                A::Bytes => Kind::Bytes,
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ReplayFieldRefV6<'a> {
    pub meta: FieldMetaV6,
    old_value: u64,
    new_value: u64,
    payload: &'a [u8],
}
impl ReplayFieldRefV6<'_> {
    pub fn field_id(&self) -> u16 {
        self.meta.field_id
    }
    pub fn field_type(&self) -> Kind {
        self.meta.field_type
    }
    pub fn slots(&self) -> (Option<u64>, Option<u64>) {
        (
            self.meta.has_old().then_some(self.old_value),
            self.meta.has_new().then_some(self.new_value),
        )
    }
    #[inline]
    fn validate(&self) -> Result<()> {
        if self.meta.field_id == 0 {
            return Err(Error::InvalidId);
        }
        if self.meta.flags & !(OLD | NEW) != 0 {
            return Err(Error::InvalidFlags);
        }
        if matches!(self.meta.field_type, Kind::U64 | Kind::I64) && self.meta.flags == (OLD | NEW) {
            return Ok(());
        }
        for (flag, v) in [(OLD, self.old_value), (NEW, self.new_value)] {
            if self.meta.flags & flag == 0 {
                if v != 0 {
                    return Err(Error::InvalidFlags);
                }
                continue;
            }
            match self.meta.field_type {
                Kind::Bool if v > 1 => return Err(Error::InvalidValue),
                Kind::U32 | Kind::I32 if u32::try_from(v).is_err() => {
                    return Err(Error::InvalidValue);
                }
                Kind::U128 | Kind::I128 => {
                    wide(bytes(self.payload, v)?)?;
                }
                Kind::Str => {
                    utf8(bytes(self.payload, v)?)?;
                }
                Kind::Bytes => {
                    bytes(self.payload, v)?;
                }
                _ => {}
            }
        }
        Ok(())
    }
}
fn bytes(payload: &[u8], slot: u64) -> Result<&[u8]> {
    let offset = slot as u32 as usize;
    let len = (slot >> 32) as usize;
    payload
        .get(offset..)
        .and_then(|s| s.get(..len))
        .ok_or(Error::InvalidRange)
}
fn utf8(value: &[u8]) -> Result<&str> {
    std::str::from_utf8(value).map_err(|_| Error::InvalidUtf8)
}
fn wide(value: &[u8]) -> Result<[u8; 16]> {
    value.try_into().map_err(|_| Error::InvalidValue)
}

macro_rules! readers {
    ($( $pair:ident, $required:ident, $kind:ident, $ty:ty, |$data:ident, $v:ident| $expr:expr );* $(;)?) => {
        impl<'a> ReplayFieldRefV6<'a> {
            $(
                pub fn $pair(self) -> Result<(Option<$ty>, Option<$ty>)> {
                    if self.meta.field_type != Kind::$kind {
                        return Err(Error::TypeMismatch {
                            id: self.meta.field_id,
                            expected: Kind::$kind,
                            actual: self.meta.field_type,
                        });
                    }
                    let $data = self.payload;
                    let decode = |$v: u64| -> Result<$ty> { Ok($expr) };
                    let (old, new) = self.slots();
                    Ok((old.map(decode).transpose()?, new.map(decode).transpose()?))
                }
            )*
        }
        macro_rules! required_fields {
            () => {
                $(
                    #[allow(clippy::needless_lifetimes)]
                    pub fn $required<'a>(&'a self, id: u16) -> Result<$ty> {
                        self.new_field(id).ok_or(Error::MissingField(id))?
                            .$pair()?.1.ok_or(Error::NullValue(id))
                    }
                )*
            }
        }
    };
}
readers! {
    bool_values,required_bool_field,Bool,bool,|_p,v|v!=0;
    u32_values,required_u32_field,U32,u32,|_p,v|v as u32;
    u64_values,required_u64_field,U64,u64,|_p,v|v;
    i32_values,required_i32_field,I32,i32,|_p,v|v as i32;
    i64_values,required_i64_field,I64,i64,|_p,v|v as i64;
    u128_values,required_u128_field,U128,u128,|p,v|u128::from_le_bytes(wide(bytes(p,v)?)?);
    i128_values,required_i128_field,I128,i128,|p,v|i128::from_le_bytes(wide(bytes(p,v)?)?);
    str_values,required_str_field,Str,&'a str,|p,v|utf8(bytes(p,v)?)?;
    bytes_values,required_bytes_field,Bytes,&'a [u8],|p,v|bytes(p,v)?;
}

/// 使用调用方的缓冲区，按 ID 直接寻址。重复 ID 取首个位置。
pub struct ReplayIndexV6<'a> {
    positions: &'a [u32],
    source: Source<'a>,
}
enum Source<'a> {
    Memory(&'a ReplayableDomainEventV6<'a>),
    Archive(&'a ReplayableDomainEventViewV6<'a>),
}
impl ReplayIndexV6<'_> {
    pub fn field(&self, id: u16) -> Option<ReplayFieldRefV6<'_>> {
        let i = *self.positions.get(usize::from(id))? as usize;
        match self.source {
            Source::Memory(e) => e.at(i),
            Source::Archive(e) => e.at(i),
        }
    }
}

macro_rules! queries {
    ($source:ident) => {
        pub fn is_created(&self) -> bool {
            self.change_type == EntityChangeTypeV6::Created.as_tag()
        }
        pub fn is_updated(&self) -> bool {
            self.change_type == EntityChangeTypeV6::Updated.as_tag()
        }
        pub fn is_deleted(&self) -> bool {
            self.change_type == EntityChangeTypeV6::Deleted.as_tag()
        }
        pub fn verify_version(&self, expected_version: u64) -> bool {
            u64::from(self.previous_lsn) == expected_version
        }

        pub fn field_change_count(&self) -> usize {
            self.metadata().len()
        }

        pub fn iter_metadata(
            &self,
        ) -> impl ExactSizeIterator<Item = FieldMetaV6> + DoubleEndedIterator + '_ {
            self.metadata().iter().map(FieldMetaV6::from)
        }
        pub fn iter(
            &self,
        ) -> impl ExactSizeIterator<Item = ReplayFieldRefV6<'_>> + DoubleEndedIterator + '_ {
            self.iter_metadata()
                .zip(self.old_values())
                .zip(self.new_values())
                .map(|((meta, &old), &new)| ReplayFieldRefV6 {
                    meta,
                    old_value: old.into(),
                    new_value: new.into(),
                    payload: self.payload(),
                })
        }
        /// 只扫描元数据与新值列。扩展值返回长度和偏移组成的槽。
        pub fn iter_new(
            &self,
        ) -> impl ExactSizeIterator<Item = (FieldMetaV6, Option<u64>)> + DoubleEndedIterator + '_ {
            self.iter_metadata()
                .zip(self.new_values())
                .map(|(m, &v)| (m, m.has_new().then_some(v.into())))
        }
        /// 只扫描元数据与旧值列，可用 rev() 逆序回滚。
        pub fn iter_old(
            &self,
        ) -> impl ExactSizeIterator<Item = (FieldMetaV6, Option<u64>)> + DoubleEndedIterator + '_ {
            self.iter_metadata()
                .zip(self.old_values())
                .map(|(m, &v)| (m, m.has_old().then_some(v.into())))
        }
        fn position(&self, id: u16) -> Option<usize> {
            if self.is_dense() {
                usize::from(id).checked_sub(1)
            } else {
                self.iter_metadata().position(|m| m.field_id == id)
            }
        }
        fn at(&self, i: usize) -> Option<ReplayFieldRefV6<'_>> {
            Some(ReplayFieldRefV6 {
                meta: self.metadata().get(i)?.into(),
                old_value: (*self.old_values().get(i)?).into(),
                new_value: (*self.new_values().get(i)?).into(),
                payload: self.payload(),
            })
        }
        pub fn field(&self, id: u16) -> Option<ReplayFieldRefV6<'_>> {
            self.at(self.position(id)?)
        }
        fn new_field(&self, id: u16) -> Option<ReplayFieldRefV6<'_>> {
            let i = self.position(id)?;
            let mut meta = FieldMetaV6::from(self.metadata().get(i)?);
            meta.flags &= NEW;
            Some(ReplayFieldRefV6 {
                meta,
                old_value: 0,
                new_value: (*self.new_values().get(i)?).into(),
                payload: self.payload(),
            })
        }
        required_fields!();
        pub fn index_in<'b>(&'b self, positions: &'b mut [u32]) -> Result<ReplayIndexV6<'b>> {
            positions.fill(u32::MAX);
            for (i, m) in self.iter_metadata().enumerate() {
                let slot = positions
                    .get_mut(usize::from(m.field_id))
                    .ok_or(Error::IndexCapacity)?;
                *slot = (*slot).min(i as u32);
            }
            Ok(ReplayIndexV6 {
                positions,
                source: Source::$source(self),
            })
        }
    };
}

#[derive(Debug)]
pub struct ReplayableDomainEventV6<'a> {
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

    fields: ReplayFieldsV6<'a>,
}
macro_rules! inline_field {
    ($method:ident,$kind:ident,$ty:ty,$convert:expr) => {
        #[inline]
        pub fn $method(&mut self, id: u16, old: Option<$ty>, new: Option<$ty>) -> Result<()> {
            self.check_field(id)?;
            self.push(id, Kind::$kind, old.map($convert), new.map($convert));
            Ok(())
        }
    };
}
impl<'arena> ReplayableDomainEventV6<'arena> {
    /// 借用事件的 rkyv 归档投影，序列化时写入紧凑的对齐归档缓冲区。
    pub fn archive_projection(&self) -> ReplayableDomainEventArchiveV6<'_> {
        ReplayableDomainEventArchiveV6 {
            magic: MAGIC,
            domain_event_type: self.domain_event_type,
            t: self.t,
            p: self.p,
            lsn: self.lsn,
            command_index: self.command_index,
            entity_id: self.entity_id,
            entity_type: self.entity_type,
            previous_lsn: self.previous_lsn,
            previous_command_index: self.previous_command_index,
            logical_ts: self.logical_ts,
            change_type: self.change_type,
            metadata: self.metadata(),
            old_values: self.old_values(),
            new_values: self.new_values(),
            payload: self.payload(),
        }
    }

    pub fn encode(&self) -> Result<AlignedVec> {
        let mut out = AlignedVec::new();
        self.encode_into(&mut out)?;
        Ok(out)
    }
    /// 清空并复用输出缓冲区。首次调用时 rkyv 可能分配线程本地工作空间。
    pub fn encode_into(&self, out: &mut AlignedVec) -> Result<usize> {
        check_change(self.change_type)?;
        out.clear();
        rkyv::api::high::to_bytes_in::<_, rkyv::rancor::Error>(
            &self.archive_projection(),
            &mut *out,
        )?;
        Ok(out.len())
    }
    /// 输入应为完整、对齐的单条归档。先检查 rkyv 结构，再校验各列的业务约束。
    pub fn view(input: &[u8]) -> Result<ReplayableDomainEventViewV6<'_>> {
        let root = rkyv::access::<ArchiveRoot, rkyv::rancor::Error>(input)?;
        if root.magic != MAGIC {
            return Err(Error::InvalidMagic);
        }
        check_change(root.change_type)?;
        if root.metadata.len() != root.old_values.len()
            || root.metadata.len() != root.new_values.len()
        {
            return Err(Error::InvalidLength);
        }
        let mut view = ReplayableDomainEventViewV6 { root, dense: true };
        let mut dense = true;
        for (i, f) in view.iter().enumerate() {
            f.validate()?;
            dense &= usize::from(f.field_id()) == i.saturating_add(1);
        }
        view.dense = dense;
        Ok(view)
    }
    queries!(Memory);
    pub fn new_at_in(
        arena: &'arena Bump,
        count: usize,
        len: usize,
        t: u8,
        p: u8,
        logical_ts: u64,
        previous_lsn: u64,
        previous_command_index: u32,
        lsn: u64,
        command_index: u32,
        entity_id: u64,
        entity_type: u8,
        change_type: u8,
    ) -> Result<Self> {
        check_change(change_type)?;
        // rkyv 默认相对指针为 i32，预留归档根和各列对齐空间。
        let limit = (i32::MAX as usize)
            .saturating_sub(std::mem::size_of::<ArchiveRoot>())
            .saturating_sub(16);
        if count.saturating_mul(20).saturating_add(len) > limit {
            return Err(Error::Overflow);
        }
        Ok(Self {
            domain_event_type: 0,
            t,
            p,
            lsn,
            command_index,
            entity_id,
            entity_type,
            previous_lsn,
            previous_command_index,
            logical_ts,
            change_type,
            fields: ReplayFieldsV6::new(arena, count, len)?,
        })
    }
    pub fn new_in(
        arena: &'arena Bump,
        count: usize,
        len: usize,
        ts: u64,
        prev: u64,
        lsn: u64,
        id: u64,
        ty: u8,
        change: u8,
    ) -> Result<Self> {
        Self::new_at_in(arena, count, len, 0, 0, ts, prev, 0, lsn, 0, id, ty, change)
    }
    pub fn new_created_in(
        arena: &'arena Bump,
        count: usize,
        len: usize,
        ts: u64,
        id: u64,
        ty: u8,
    ) -> Result<Self> {
        Self::new_in(arena, count, len, ts, 0, 0, id, ty, 0)
    }
    pub fn new_updated_in(
        arena: &'arena Bump,
        count: usize,
        len: usize,
        ts: u64,
        prev: u64,
        lsn: u64,
        id: u64,
        ty: u8,
    ) -> Result<Self> {
        Self::new_in(arena, count, len, ts, prev, lsn, id, ty, 1)
    }
    pub fn new_deleted_in(
        arena: &'arena Bump,
        count: usize,
        len: usize,
        ts: u64,
        prev: u64,
        lsn: u64,
        id: u64,
        ty: u8,
    ) -> Result<Self> {
        Self::new_in(arena, count, len, ts, prev, lsn, id, ty, 2)
    }
    pub fn field_changes(&self) -> &ReplayFieldsV6<'arena> {
        &self.fields
    }
    pub fn metadata(&self) -> &[FieldMetaV6] {
        &self.fields.metadata
    }
    pub fn old_values(&self) -> &[u64] {
        &self.fields.old_values
    }
    pub fn new_values(&self) -> &[u64] {
        &self.fields.new_values
    }
    pub fn payload(&self) -> &[u8] {
        &self.fields.payload
    }
    pub fn is_dense(&self) -> bool {
        self.fields.dense
    }
    #[inline]
    fn check_field(&self, id: u16) -> Result<()> {
        if id == 0 {
            return Err(Error::InvalidId);
        }
        if self.fields.metadata.len() == self.fields.metadata.capacity() {
            return Err(Error::FieldCapacity);
        }
        Ok(())
    }
    #[inline]
    fn push(&mut self, field_id: u16, field_type: Kind, old: Option<u64>, new: Option<u64>) {
        let flags = u8::from(old.is_some()) | (u8::from(new.is_some()) << 1);
        self.fields.append(
            FieldMetaV6 {
                field_id,
                field_type,
                flags,
            },
            old.unwrap_or_default(),
            new.unwrap_or_default(),
        );
    }
    inline_field!(add_u64, U64, u64, std::convert::identity);
    inline_field!(add_u32, U32, u32, u64::from);
    inline_field!(add_bool, Bool, bool, u64::from);
    inline_field!(add_i32, I32, i32, |n| u64::from(n as u32));
    inline_field!(add_i64, I64, i64, |n| n as u64);

    fn extended(
        &mut self,
        id: u16,
        kind: Kind,
        old: Option<&[u8]>,
        new: Option<&[u8]>,
    ) -> Result<()> {
        self.check_field(id)?;
        let required = old
            .unwrap_or_default()
            .len()
            .checked_add(new.unwrap_or_default().len())
            .ok_or(Error::Overflow)?;
        if required
            > self
                .fields
                .payload
                .capacity()
                .saturating_sub(self.fields.payload.len())
        {
            return Err(Error::PayloadCapacity);
        }
        let mut append = |s: &[u8]| {
            let slot = ((s.len() as u64) << 32) | self.fields.payload.len() as u64;
            self.fields.payload.extend_from_slice(s);
            slot
        };
        let old = old.map(&mut append);
        let new = new.map(append);
        self.push(id, kind, old, new);
        Ok(())
    }
    pub fn add_bytes(&mut self, id: u16, old: Option<&[u8]>, new: Option<&[u8]>) -> Result<()> {
        self.extended(id, Kind::Bytes, old, new)
    }
    pub fn add_str(&mut self, id: u16, old: Option<&str>, new: Option<&str>) -> Result<()> {
        self.extended(
            id,
            Kind::Str,
            old.map(str::as_bytes),
            new.map(str::as_bytes),
        )
    }

    fn add_wide(
        &mut self,
        id: u16,
        kind: Kind,
        old: Option<[u8; 16]>,
        new: Option<[u8; 16]>,
    ) -> Result<()> {
        self.extended(
            id,
            kind,
            old.as_ref().map(|v| v.as_slice()),
            new.as_ref().map(|v| v.as_slice()),
        )
    }
    pub fn add_u128(&mut self, id: u16, old: Option<u128>, new: Option<u128>) -> Result<()> {
        self.add_wide(
            id,
            Kind::U128,
            old.map(u128::to_le_bytes),
            new.map(u128::to_le_bytes),
        )
    }
    pub fn add_i128(&mut self, id: u16, old: Option<i128>, new: Option<i128>) -> Result<()> {
        self.add_wide(
            id,
            Kind::I128,
            old.map(i128::to_le_bytes),
            new.map(i128::to_le_bytes),
        )
    }
}
// AsVec 归档后不再持有投影的引用。此处固定投影的类型参数，实际归档借用期由视图约束。
type ArchiveRoot = ArchivedReplayableDomainEventArchiveV6<'static>;

/// 已校验的只读视图。列和扩展数据直接借用输入缓冲区。
pub struct ReplayableDomainEventViewV6<'a> {
    root: &'a ArchiveRoot,
    dense: bool,
}
impl<'a> std::ops::Deref for ReplayableDomainEventViewV6<'a> {
    type Target = ArchiveRoot;
    fn deref(&self) -> &Self::Target {
        self.root
    }
}
impl ReplayableDomainEventViewV6<'_> {
    pub fn metadata(&self) -> &[ArchivedFieldMetaV6] {
        &self.root.metadata
    }
    pub fn old_values(&self) -> &[rkyv::Archived<u64>] {
        &self.root.old_values
    }
    pub fn new_values(&self) -> &[rkyv::Archived<u64>] {
        &self.root.new_values
    }
    pub fn payload(&self) -> &[u8] {
        &self.root.payload
    }
    pub fn is_dense(&self) -> bool {
        self.dense
    }
    queries!(Archive);
}
