//! 与 REV3 共用线格式和借用字段。内存事件将元数据、旧值、新值分别连续存放。
//! 所有容量均在构造时确定，调用者负责为 Bump 预留足够的空间。
#![allow(clippy::too_many_arguments)]

use ReplayErrorV4 as Error;
use ReplayFieldTypeV4 as Kind;
use bumpalo::Bump;
use bumpalo::collections::Vec as BumpVec;

use super::entity_replayable_event_v2::EntityChangeTypeV2;
use super::entity_replayable_event_v3::{
    HEADER, NEW, OLD, RECORD, ReplayFieldChangeV3 as Change, ReplayableDomainEventV3, check_change,
    layout, required_fields,
};
pub use super::entity_replayable_event_v3::{
    ReplayErrorV3 as ReplayErrorV4, ReplayFieldRefV3 as ReplayFieldRefV4,
    ReplayableDomainEventViewV3 as ReplayableDomainEventViewV4,
};
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, rkyv::Archive, rkyv::Serialize)]
pub enum ReplayFieldTypeV4 {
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
pub struct FieldMetaV4 {
    pub field_id: u16,
    pub field_type: Kind,
    pub flags: u8,
}
const _: [(); 4] = [(); std::mem::size_of::<FieldMetaV4>()];

/// rkyv 归档使用的借用投影。它把 V4 的列复制到对齐归档缓冲区，读取时可直接借用。
#[derive(rkyv::Archive, rkyv::Serialize)]
pub struct ReplayableDomainEventArchiveV4<'a> {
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
    pub metadata: &'a [FieldMetaV4],
    #[rkyv(with = rkyv::with::AsVec)]
    pub old_values: &'a [u64],
    #[rkyv(with = rkyv::with::AsVec)]
    pub new_values: &'a [u64],
    #[rkyv(with = rkyv::with::AsVec)]
    pub payload: &'a [u8],
}
impl FieldMetaV4 {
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
pub struct ReplayFieldsV4<'a> {
    metadata: BumpVec<'a, FieldMetaV4>,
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
impl<'a> ReplayFieldsV4<'a> {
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
    fn append(&mut self, meta: FieldMetaV4, old: u64, new: u64) {
        self.metadata.push(meta);
        self.dense &= usize::from(meta.field_id) == self.metadata.len();
        self.old_values.push(old);
        self.new_values.push(new);
    }
    fn position(&self, id: u16) -> Option<usize> {
        if self.dense {
            usize::from(id).checked_sub(1)
        } else {
            self.metadata.iter().position(|m| m.field_id == id)
        }
    }
    fn at(&self, i: usize) -> Option<ReplayFieldRefV4<'_>> {
        Some(field_ref(
            *self.metadata.get(i)?,
            *self.old_values.get(i)?,
            *self.new_values.get(i)?,
            &self.payload,
        ))
    }
}

#[inline]
fn field_ref(
    meta: FieldMetaV4,
    old_value: u64,
    new_value: u64,
    payload: &[u8],
) -> ReplayFieldRefV4<'_> {
    ReplayFieldRefV4 {
        change: Change {
            field_id: meta.field_id,
            field_type: meta.field_type,
            flags: meta.flags,
            old_value,
            new_value,
        },
        payload,
    }
}

/// 按 ID 直接寻址，空槽为 u32::MAX，重复 ID 保留第一次出现的位置。
pub struct ReplayIndexV4<'a> {
    positions: &'a [u32],
    fields: &'a ReplayFieldsV4<'a>,
}
impl ReplayIndexV4<'_> {
    pub fn field(&self, id: u16) -> Option<ReplayFieldRefV4<'_>> {
        self.fields
            .at(*self.positions.get(usize::from(id))? as usize)
    }
}
#[derive(Debug)]
pub struct ReplayableDomainEventV4<'a> {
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

    fields: ReplayFieldsV4<'a>,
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
impl<'arena> ReplayableDomainEventV4<'arena> {
    /// 借用事件的 rkyv 归档投影，序列化时写入紧凑的对齐归档缓冲区。
    pub fn archive_projection(&self) -> ReplayableDomainEventArchiveV4<'_> {
        ReplayableDomainEventArchiveV4 {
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

    /// 将 V4 列写入可复用的 rkyv 对齐缓冲区。该格式与 REV3 帧格式不同。
    pub fn encode_rkyv_into(
        &self,
        out: &mut rkyv::util::AlignedVec,
    ) -> std::result::Result<usize, rkyv::rancor::Error> {
        out.clear();
        rkyv::api::high::to_bytes_in::<_, rkyv::rancor::Error>(
            &self.archive_projection(),
            &mut *out,
        )?;
        Ok(out.len())
    }

    /// 对归档字节执行 rkyv 校验并借用归档事件。
    pub fn rkyv_view<'a>(
        input: &'a [u8],
    ) -> std::result::Result<&'a ArchivedReplayableDomainEventArchiveV4<'a>, rkyv::rancor::Error>
    {
        rkyv::api::high::access::<ArchivedReplayableDomainEventArchiveV4, rkyv::rancor::Error>(
            input,
        )
    }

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
        layout(count, len)?;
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
            fields: ReplayFieldsV4::new(arena, count, len)?,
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

    pub fn field_changes(&self) -> &ReplayFieldsV4<'arena> {
        &self.fields
    }
    pub fn field_change_count(&self) -> usize {
        self.metadata().len()
    }
    pub fn metadata(&self) -> &[FieldMetaV4] {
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
    pub fn iter_metadata(&self) -> std::slice::Iter<'_, FieldMetaV4> {
        self.metadata().iter()
    }
    pub fn iter(
        &self,
    ) -> impl ExactSizeIterator<Item = ReplayFieldRefV4<'_>> + DoubleEndedIterator {
        self.iter_metadata()
            .zip(self.old_values())
            .zip(self.new_values())
            .map(|((&m, &old), &new)| field_ref(m, old, new, self.payload()))
    }
    /// 只读新值列。变长值的槽为 REV3 描述符，引用当前事件的 payload。
    pub fn iter_new(
        &self,
    ) -> impl ExactSizeIterator<Item = (FieldMetaV4, Option<u64>)> + DoubleEndedIterator + '_ {
        self.iter_metadata()
            .zip(self.new_values())
            .map(|(&m, &v)| (m, m.has_new().then_some(v)))
    }
    /// 只读旧值列，可用 rev() 逆序回放。
    pub fn iter_old(
        &self,
    ) -> impl ExactSizeIterator<Item = (FieldMetaV4, Option<u64>)> + DoubleEndedIterator + '_ {
        self.iter_metadata()
            .zip(self.old_values())
            .map(|(&m, &v)| (m, m.has_old().then_some(v)))
    }
    pub fn field(&self, id: u16) -> Option<ReplayFieldRefV4<'_>> {
        self.fields.at(self.fields.position(id)?)
    }
    fn new_field(&self, id: u16) -> Option<ReplayFieldRefV4<'_>> {
        let pos = self.fields.position(id)?;
        let mut meta = *self.metadata().get(pos)?;
        meta.flags &= NEW;
        Some(field_ref(
            meta,
            0,
            *self.new_values().get(pos)?,
            self.payload(),
        ))
    }
    required_fields!();
    pub fn index_in<'b>(&'b self, positions: &'b mut [u32]) -> Result<ReplayIndexV4<'b>> {
        positions.fill(u32::MAX);
        for (i, m) in self.iter_metadata().enumerate() {
            let slot = positions
                .get_mut(usize::from(m.field_id))
                .ok_or(Error::IndexCapacity)?;
            *slot = (*slot).min(i as u32);
        }
        Ok(ReplayIndexV4 {
            positions,
            fields: &self.fields,
        })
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
            FieldMetaV4 {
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
        self.check_field(id)?;
        let payload = &mut self.fields.payload;
        let required = match (old.is_some(), new.is_some()) {
            (true, true) => 32,
            (false, false) => 0,
            _ => 16,
        };
        if payload.capacity().saturating_sub(payload.len()) < required {
            return Err(Error::PayloadCapacity);
        }
        let mut append = |v: [u8; 16]| {
            let slot = (16u64 << 32) | payload.len() as u64;
            payload.extend_from_slice(&v);
            slot
        };
        let old = old.map(&mut append);
        let new = new.map(append);
        self.push(id, kind, old, new);
        Ok(())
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
    #[allow(clippy::arithmetic_side_effects)] // layout 已验证上界
    pub fn encoded_len(&self) -> usize {
        // 构造时已校验容量上界。
        HEADER + RECORD * self.field_change_count() + self.fields.payload.len()
    }
    #[allow(clippy::arithmetic_side_effects)] // layout 已检查记录区大小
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
            (self.field_change_count() as u32),
            (self.fields.payload.len() as u32)
        );

        let (records, payload) = dst.split_at_mut(self.field_change_count() * RECORD);
        for (chunk, field) in records
            .as_chunks_mut::<RECORD>()
            .0
            .iter_mut()
            .zip(self.iter())
        {
            let f = field.change;
            let (old, rest) = chunk.split_at_mut(8);
            let (new, meta) = rest.split_at_mut(8);
            old.copy_from_slice(&f.old_value.to_le_bytes());
            new.copy_from_slice(&f.new_value.to_le_bytes());
            let [lo, hi] = f.field_id.to_le_bytes();
            meta.copy_from_slice(&[lo, hi, f.field_type as u8, f.flags]);
        }
        payload.copy_from_slice(self.payload());
        #[cfg(feature = "copy-contract")]
        crate::harness::copy_guard::CopyProbe::record_serialized(len);
        Ok(len)
    }
    pub fn view(input: &[u8]) -> Result<ReplayableDomainEventViewV4<'_>> {
        ReplayableDomainEventViewV4::view(input)
    }
    /// 增量校验并访问。后续记录出错时，先前的回调已执行。需整帧原子性时使用 view。
    pub fn visit_fields<'b>(
        input: &'b [u8],
        visit: impl FnMut(ReplayFieldRefV4<'b>),
    ) -> Result<()> {
        ReplayableDomainEventViewV4::parse_header(input)?.visit_checked(visit)
    }
    pub fn decode_in(arena: &'arena Bump, input: &[u8]) -> Result<Self> {
        let v = ReplayableDomainEventViewV4::parse_header(input)?;
        let mut event = Self::new_at_in(
            arena,
            v.record_count(),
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

        event.fields.payload.extend_from_slice(v.payload);
        #[cfg(feature = "copy-contract")]
        crate::harness::copy_guard::CopyProbe::record_copy(v.payload.len());
        v.visit_checked(|f| {
            #[cfg(feature = "work-contract")]
            crate::harness::work_guard::WorkProbe::record_field();
            event.append_change(f.change);
        })?;
        #[cfg(feature = "copy-contract")]
        crate::harness::copy_guard::CopyProbe::record_deserialized(input.len());
        Ok(event)
    }
    fn append_change(&mut self, c: Change) {
        self.fields.append(
            FieldMetaV4 {
                field_id: c.field_id,
                field_type: c.field_type,
                flags: c.flags,
            },
            c.old_value,
            c.new_value,
        )
    }
    pub fn from_v3_in(arena: &'arena Bump, v: &ReplayableDomainEventV3<'_>) -> Result<Self> {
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

        event.fields.payload.extend_from_slice(&v.payload);
        for &change in v.field_changes() {
            event.append_change(change)
        }
        Ok(event)
    }
}
