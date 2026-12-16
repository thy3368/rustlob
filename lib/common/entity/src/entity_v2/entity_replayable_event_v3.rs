//! REV3 固定小端格式。实体内部显式分配稳定的非零字段 ID。
//! 58 字节头后紧跟 20 字节记录（旧值、新值、ID、类型、存在位）与扩展区。
//! 扩展槽低 32 位为偏移，高 32 位为长度。i32 按 u32 位模式零扩展。
#![allow(clippy::too_many_arguments)]

use ReplayErrorV3 as Error;
use ReplayFieldTypeV3 as Kind;
use bumpalo::Bump;
use bumpalo::collections::Vec as BumpVec;

use super::entity_replayable_event_v2::{EntityChangeTypeV2, ReplayableDomainEventV2};
type Result<T> = std::result::Result<T, Error>;
pub(super) const HEADER: usize = 58;
pub(super) const RECORD: usize = 20;
pub(super) const OLD: u8 = 1;
pub(super) const NEW: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("REV3 {self:?}")]
pub enum ReplayErrorV3 {
    FieldCapacity,
    PayloadCapacity,
    IndexCapacity,
    BufferTooSmall,
    InvalidId,
    MissingField(u16),
    NullValue(u16),
    TypeMismatch {
        id: u16,
        expected: Kind,
        actual: Kind,
    },
    InvalidMagic,
    InvalidVersion,
    InvalidLength,
    InvalidChange,
    InvalidType,
    InvalidFlags,
    InvalidValue,
    InvalidRange,
    InvalidUtf8,
    UnknownV2Field,
    Overflow,
}

pub use super::entity_replayable_event_v4::ReplayFieldTypeV4 as ReplayFieldTypeV3;
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplayFieldChangeV3 {
    pub(super) old_value: u64,
    pub(super) new_value: u64,
    pub(super) field_id: u16,
    pub(super) field_type: Kind,
    pub(super) flags: u8,
}
const _: [(); 24] = [(); std::mem::size_of::<ReplayFieldChangeV3>()];

impl ReplayFieldChangeV3 {
    pub fn field_id(&self) -> u16 {
        self.field_id
    }
    pub fn field_type(&self) -> Kind {
        self.field_type
    }
    /// 内联值或扩展区描述符。两个存在位分别区分缺值与零。
    pub fn slots(&self) -> (Option<u64>, Option<u64>) {
        (
            (self.flags & OLD != 0).then_some(self.old_value),
            (self.flags & NEW != 0).then_some(self.new_value),
        )
    }
}

/// 绑定到所属事件的只读字段，内存事件与日志视图共用。
#[derive(Debug, Clone, Copy)]
pub struct ReplayFieldRefV3<'a> {
    pub change: ReplayFieldChangeV3,
    pub(super) payload: &'a [u8],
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
    ($( $pair:ident,$required:ident,$kind:ident,$ty:ty, |$data:ident,$v:ident| $expr:expr );* $(;)?)=>{
        impl<'a> ReplayFieldRefV3<'a>{
            $(pub fn $pair(self)->Result<(Option<$ty>,Option<$ty>)>{
                let change=self.change;
                if change.field_type!=Kind::$kind{
                    return Err(Error::TypeMismatch{id:change.field_id,expected:Kind::$kind,actual:change.field_type});
                }
                let $data=self.payload;
                let decode=|$v:u64|->Result<$ty>{Ok($expr)};
                let (old,new)=change.slots();
                Ok((old.map(decode).transpose()?,new.map(decode).transpose()?))
            })*
        }
        macro_rules! required_fields {
            ()=>{$(#[allow(clippy::needless_lifetimes)] pub fn $required<'a>(&'a self,id:u16)->Result<$ty>{
                self.new_field(id).ok_or(Error::MissingField(id))?.$pair()?.1.ok_or(Error::NullValue(id))
            })*}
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

pub(super) use required_fields;

macro_rules! event {
    ($name:ident,$fields:ty,$payload:ty) => {
        #[derive(Debug)]
        pub struct $name<'a> {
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
            field_changes: $fields,
            pub(super) payload: $payload,
        }
        impl<'arena> $name<'arena> {
            pub fn is_created(&self) -> bool {
                self.change_type == EntityChangeTypeV2::Created.as_tag()
            }
            pub fn is_updated(&self) -> bool {
                self.change_type == EntityChangeTypeV2::Updated.as_tag()
            }
            pub fn is_deleted(&self) -> bool {
                self.change_type == EntityChangeTypeV2::Deleted.as_tag()
            }
            pub fn verify_version(&self, expected_version: u64) -> bool {
                self.previous_lsn == expected_version
            }
            pub fn field_change_count(&self) -> usize {
                self.iter().len()
            }
            pub fn field(&self, id: u16) -> Option<ReplayFieldRefV3<'_>> {
                self.iter().find(|f| f.change.field_id == id)
            }
            fn new_field(&self, id: u16) -> Option<ReplayFieldRefV3<'_>> {
                let mut f = self.field(id)?;
                f.change.flags &= NEW;
                Some(f)
            }
            required_fields!();
        }
    };
}
event!(
    ReplayableDomainEventV3,
    BumpVec<'a, ReplayFieldChangeV3>,
    BumpVec<'a, u8>
);
event!(ReplayableDomainEventViewV3, &'a [u8], &'a [u8]);

/// 调用方提供按字段 ID 直接寻址的槽位。重复 ID 保留首条。
pub struct ReplayIndexV3<'a> {
    positions: &'a [usize],
    fields: &'a [ReplayFieldChangeV3],
    payload: &'a [u8],
}
impl ReplayIndexV3<'_> {
    pub fn field(&self, id: u16) -> Option<ReplayFieldRefV3<'_>> {
        let change = *self.fields.get(*self.positions.get(usize::from(id))?)?;
        Some(ReplayFieldRefV3 {
            change,
            payload: self.payload,
        })
    }
}

pub(super) fn check_change(tag: u8) -> Result<()> {
    match tag {
        0..=2 => Ok(()),
        _ => Err(Error::InvalidChange),
    }
}
pub(super) fn layout(count: usize, len: usize) -> Result<usize> {
    u32::try_from(count)
        .and_then(|_| u32::try_from(len))
        .map_err(|_| Error::Overflow)?;
    count
        .checked_mul(RECORD)
        .and_then(|n| n.checked_add(HEADER))
        .and_then(|n| n.checked_add(len))
        .ok_or(Error::Overflow)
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
impl<'a> ReplayableDomainEventV3<'a> {
    pub fn new_at_in(
        arena: &'a Bump,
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
        layout(count, len)?;
        let mut field_changes = BumpVec::new_in(arena);
        field_changes
            .try_reserve_exact(count)
            .map_err(|_| Error::FieldCapacity)?;
        let mut payload = BumpVec::new_in(arena);
        payload
            .try_reserve_exact(len)
            .map_err(|_| Error::PayloadCapacity)?;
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
            field_changes,
            payload,
        })
    }
    pub fn new_in(
        arena: &'a Bump,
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
        arena: &'a Bump,
        count: usize,
        len: usize,
        ts: u64,
        id: u64,
        ty: u8,
    ) -> Result<Self> {
        Self::new_in(arena, count, len, ts, 0, 0, id, ty, 0)
    }
    pub fn new_updated_in(
        arena: &'a Bump,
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
        arena: &'a Bump,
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
    pub fn field_changes(&self) -> &[ReplayFieldChangeV3] {
        &self.field_changes
    }
    pub fn iter(&self) -> impl ExactSizeIterator<Item = ReplayFieldRefV3<'_>> {
        self.field_changes.iter().map(|&change| ReplayFieldRefV3 {
            change,
            payload: &self.payload,
        })
    }
    pub fn index_in<'b>(&'b self, positions: &'b mut [usize]) -> Result<ReplayIndexV3<'b>> {
        positions.fill(usize::MAX);
        for (i, f) in self.field_changes.iter().enumerate() {
            let slot = positions
                .get_mut(usize::from(f.field_id))
                .ok_or(Error::IndexCapacity)?;
            *slot = (*slot).min(i);
        }
        Ok(ReplayIndexV3 {
            positions,
            fields: &self.field_changes,
            payload: &self.payload,
        })
    }
    #[inline]
    fn check_field(&self, id: u16) -> Result<()> {
        if id == 0 {
            return Err(Error::InvalidId);
        }
        if self.field_changes.len() == self.field_changes.capacity() {
            return Err(Error::FieldCapacity);
        }
        Ok(())
    }
    #[inline]
    fn push(&mut self, field_id: u16, field_type: Kind, old: Option<u64>, new: Option<u64>) {
        self.field_changes.push(ReplayFieldChangeV3 {
            field_id,
            field_type,
            old_value: old.unwrap_or_default(),
            new_value: new.unwrap_or_default(),
            flags: u8::from(old.is_some()) | (u8::from(new.is_some()) << 1),
        });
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
        if required > self.payload.capacity().saturating_sub(self.payload.len()) {
            return Err(Error::PayloadCapacity);
        }
        let mut append = |s: &[u8]| {
            let slot = ((s.len() as u64) << 32) | self.payload.len() as u64;
            self.payload.extend_from_slice(s);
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
    pub fn add_u128(&mut self, id: u16, old: Option<u128>, new: Option<u128>) -> Result<()> {
        self.extended(
            id,
            Kind::U128,
            old.map(u128::to_le_bytes).as_ref().map(<[_; 16]>::as_slice),
            new.map(u128::to_le_bytes).as_ref().map(<[_; 16]>::as_slice),
        )
    }
    pub fn add_i128(&mut self, id: u16, old: Option<i128>, new: Option<i128>) -> Result<()> {
        self.extended(
            id,
            Kind::I128,
            old.map(i128::to_le_bytes).as_ref().map(<[_; 16]>::as_slice),
            new.map(i128::to_le_bytes).as_ref().map(<[_; 16]>::as_slice),
        )
    }
    #[allow(clippy::arithmetic_side_effects)] // layout 已验证上界
    pub fn encoded_len(&self) -> usize {
        // 构造时已校验容量上界。
        HEADER + RECORD * self.field_changes.len() + self.payload.len()
    }
    pub fn encode_into(&self, out: &mut [u8]) -> Result<usize> {
        check_change(self.change_type)?;
        let len = self.encoded_len();
        let mut dst = out.get_mut(..len).ok_or(Error::BufferTooSmall)?;
        macro_rules! put {
            ($($value:expr),*)=>{$({
                let raw=$value.to_le_bytes();
                let (head,tail)=dst.split_at_mut(raw.len());
                head.copy_from_slice(&raw);
                dst=tail;
            })*}
        }
        put!(
            u32::from_le_bytes(*b"REV3"),
            3u8,
            self.domain_event_type,
            self.t,
            self.p,
            self.lsn,
            self.command_index,
            self.entity_id,
            self.entity_type,
            self.previous_lsn,
            self.previous_command_index,
            self.logical_ts,
            self.change_type,
            (self.field_changes.len() as u32),
            (self.payload.len() as u32)
        );
        for f in &self.field_changes {
            put!(
                f.old_value,
                f.new_value,
                f.field_id,
                (f.field_type as u8),
                f.flags
            );
        }
        dst.copy_from_slice(&self.payload);
        #[cfg(feature = "copy-contract")]
        crate::harness::copy_guard::CopyProbe::record_serialized(len);
        Ok(len)
    }

    pub fn view(input: &[u8]) -> Result<ReplayableDomainEventViewV3<'_>> {
        ReplayableDomainEventViewV3::view(input)
    }
    pub fn decode_in(arena: &'a Bump, input: &[u8]) -> Result<Self> {
        let v = Self::view(input)?;
        let mut event = Self::new_at_in(
            arena,
            v.field_change_count(),
            v.payload.len(),
            v.t,
            v.p,
            v.logical_ts,
            v.previous_lsn,
            v.previous_command_index,
            v.lsn,
            v.command_index,
            v.entity_id,
            v.entity_type,
            v.change_type,
        )?;
        event.domain_event_type = v.domain_event_type;
        event.payload.extend_from_slice(v.payload);
        #[cfg(feature = "copy-contract")]
        crate::harness::copy_guard::CopyProbe::record_copy(v.payload.len());
        for field in v.iter() {
            #[cfg(feature = "work-contract")]
            crate::harness::work_guard::WorkProbe::record_field();
            event.field_changes.push(field.change)
        }
        #[cfg(feature = "copy-contract")]
        crate::harness::copy_guard::CopyProbe::record_deserialized(input.len());
        Ok(event)
    }

    /// V2 无存在位，空数值按缺值处理。字符串和字节串保留零长度，
    /// 但创建时的空旧值、删除时的空新值视为缺值。
    pub fn from_v2_in(
        arena: &'a Bump,
        source: &ReplayableDomainEventV2<'_>,
        payload_capacity: usize,
        mut map: impl FnMut(&str) -> Option<(u16, Kind)>,
    ) -> Result<Self> {
        let mut event = Self::new_at_in(
            arena,
            source.field_changes.len(),
            payload_capacity,
            source.t,
            source.p,
            source.logical_ts,
            source.previous_lsn,
            source.previous_command_index,
            source.lsn,
            source.command_index,
            source.entity_id,
            source.entity_type,
            source.change_type,
        )?;
        event.domain_event_type = source.domain_event_type;
        for f in &source.field_changes {
            let (id, kind) = map(f.field_name_as_str().map_err(|_| Error::InvalidUtf8)?)
                .ok_or(Error::UnknownV2Field)?;
            let old = f
                .old_value
                .get(..usize::from(f.old_value_len))
                .ok_or(Error::InvalidLength)?;
            let new = f
                .new_value
                .get(..usize::from(f.new_value_len))
                .ok_or(Error::InvalidLength)?;
            macro_rules! number {
                ($method:ident) => {
                    event.$method(id, parse(old)?, parse(new)?)?
                };
            }
            match kind {
                Kind::Bool => number!(add_bool),
                Kind::U32 => number!(add_u32),
                Kind::U64 => number!(add_u64),
                Kind::I32 => number!(add_i32),
                Kind::I64 => number!(add_i64),
                Kind::U128 => number!(add_u128),
                Kind::I128 => number!(add_i128),
                Kind::Str | Kind::Bytes => {
                    let old = Some(old).filter(|s| !(s.is_empty() && source.is_created()));
                    let new = Some(new).filter(|s| !(s.is_empty() && source.is_deleted()));
                    if kind == Kind::Str {
                        event.add_str(id, old.map(utf8).transpose()?, new.map(utf8).transpose()?)?
                    } else {
                        event.add_bytes(id, old, new)?
                    }
                }
            }
        }
        Ok(event)
    }
}
fn parse<T: std::str::FromStr>(s: &[u8]) -> Result<Option<T>> {
    if s.is_empty() {
        return Ok(None);
    }
    utf8(s)?.parse().map(Some).map_err(|_| Error::InvalidValue)
}

fn take<const N: usize>(src: &mut &[u8]) -> Result<[u8; N]> {
    let (head, tail) = src.split_first_chunk::<N>().ok_or(Error::InvalidLength)?;
    *src = tail;
    Ok(*head)
}
#[inline]
fn record(src: &[u8; RECORD]) -> Result<ReplayFieldChangeV3> {
    let mut src = src.as_slice();
    let old_value = u64::from_le_bytes(take(&mut src)?);
    let new_value = u64::from_le_bytes(take(&mut src)?);
    let field_id = u16::from_le_bytes(take(&mut src)?);
    let [tag, flags] = take(&mut src)?;
    let field_type = match tag {
        1 => Kind::Bool,
        2 => Kind::U32,
        3 => Kind::U64,
        4 => Kind::I32,
        5 => Kind::I64,
        6 => Kind::U128,
        7 => Kind::I128,
        8 => Kind::Str,
        9 => Kind::Bytes,
        _ => return Err(Error::InvalidType),
    };
    Ok(ReplayFieldChangeV3 {
        old_value,
        new_value,
        field_id,
        field_type,
        flags,
    })
}
impl ReplayFieldChangeV3 {
    #[inline]
    fn validate(&self, payload: &[u8]) -> Result<()> {
        if self.field_id == 0 {
            return Err(Error::InvalidId);
        }
        if self.flags & !(OLD | NEW) != 0 {
            return Err(Error::InvalidFlags);
        }
        if matches!(self.field_type, Kind::U64 | Kind::I64) && self.flags == (OLD | NEW) {
            return Ok(());
        }
        for (flag, v) in [(OLD, self.old_value), (NEW, self.new_value)] {
            if self.flags & flag == 0 {
                if v != 0 {
                    return Err(Error::InvalidFlags);
                }
                continue;
            }
            match self.field_type {
                Kind::Bool if v > 1 => return Err(Error::InvalidValue),
                Kind::U32 | Kind::I32 if u32::try_from(v).is_err() => {
                    return Err(Error::InvalidValue);
                }
                Kind::U128 | Kind::I128 => {
                    wide(bytes(payload, v)?)?;
                }
                Kind::Str => {
                    utf8(bytes(payload, v)?)?;
                }
                Kind::Bytes => {
                    bytes(payload, v)?;
                }
                _ => {}
            }
        }
        Ok(())
    }
}
impl<'a> ReplayableDomainEventViewV3<'a> {
    /// 先校验整帧，再允许借用回放。拒绝尾随数据。
    pub fn view(input: &'a [u8]) -> Result<Self> {
        let view = Self::parse_header(input)?;
        view.visit_checked(|_| {})?;
        Ok(view)
    }
    pub(super) fn record_count(&self) -> usize {
        self.field_changes.as_chunks::<RECORD>().0.len()
    }
    pub(super) fn visit_checked(&self, mut visit: impl FnMut(ReplayFieldRefV3<'a>)) -> Result<()> {
        for chunk in self.field_changes.as_chunks::<RECORD>().0 {
            let change = record(chunk)?;
            change.validate(self.payload)?;
            visit(ReplayFieldRefV3 {
                change,
                payload: self.payload,
            })
        }
        Ok(())
    }
    pub(super) fn parse_header(input: &'a [u8]) -> Result<Self> {
        let mut src = input;
        macro_rules! get {
            ($ty:ty) => {
                <$ty>::from_le_bytes(take(&mut src)?)
            };
        }
        if &take(&mut src)? != b"REV3" {
            return Err(Error::InvalidMagic);
        }
        if get!(u8) != 3 {
            return Err(Error::InvalidVersion);
        }
        let [domain_event_type, t, p] = take(&mut src)?;
        let lsn = get!(u64);
        let command_index = get!(u32);
        let entity_id = get!(u64);
        let entity_type = get!(u8);
        let previous_lsn = get!(u64);
        let previous_command_index = get!(u32);
        let logical_ts = get!(u64);
        let change_type = get!(u8);
        check_change(change_type)?;
        let count = get!(u32) as usize;
        let len = get!(u32) as usize;
        if layout(count, len)? != input.len() {
            return Err(Error::InvalidLength);
        }
        let (field_changes, payload) = src.split_at(count * RECORD);
        Ok(Self {
            domain_event_type,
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
            field_changes,
            payload,
        })
    }
    #[allow(clippy::disallowed_macros)] // 已校验的不可变记录
    pub fn iter(&self) -> impl ExactSizeIterator<Item = ReplayFieldRefV3<'a>> + '_ {
        self.field_changes
            .as_chunks::<RECORD>()
            .0
            .iter()
            .map(|chunk| {
                // view 已验证所有不可变记录。
                let Ok(change) = record(chunk) else {
                    unreachable!()
                };
                ReplayFieldRefV3 {
                    change,
                    payload: self.payload,
                }
            })
    }
}
