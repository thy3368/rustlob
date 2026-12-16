//! cargo run --release -p entity --example replayable_domain_event_v4_profile
#![allow(
    clippy::print_stdout,
    clippy::disallowed_macros,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]
#[allow(dead_code)]
mod replay_profile;
use std::hint::black_box;
use std::mem::size_of;

use bumpalo::Bump;
use bumpalo::collections::Vec as AVec;
use entity::harness::alloc_guard::AllocationProbe;
use entity::{
    ReplayFieldTypeV4 as Kind, ReplayableDomainEventV3 as Aos, ReplayableDomainEventV4 as Hybrid,
};
use replay_profile::{EVENTS, FIELDS, Result, arena, kernel_probe};

fn profile(name: &str, mut batch: impl FnMut() -> Result<()>) -> Result<()> {
    replay_profile::latency(name, &mut batch)?;

    let (result, allocations) = AllocationProbe::measure(|| (0..1000).try_for_each(|_| batch()));
    result?;
    println!("{name} {allocations:?}");
    allocations.check_zero_heap_activity()?;

    if let Some(probe) = kernel_probe()? {
        let (_, hot) = probe.measure(|| (0..1000).try_for_each(|_| batch()))?;
        println!("{name} hot={hot:?}");
        hot.check_zero_syscalls()?;
    } else {
        println!("{name} kernel=unsupported");
    }
    Ok(())
}

// 纯 SoA 对照组。仅支持实验负载，头部按同样的字段宽度预留。
struct Pure<'a> {
    _header: [u64; 6],
    ids: AVec<'a, u16>,
    types: AVec<'a, Kind>,
    flags: AVec<'a, u8>,
    old: AVec<'a, u64>,
    new: AVec<'a, u64>,
    payload: AVec<'a, u8>,
}
impl<'a> Pure<'a> {
    fn new(a: &'a Bump, n: usize, len: usize) -> Self {
        Self {
            _header: [n as u64; 6],
            ids: AVec::with_capacity_in(n, a),
            types: AVec::with_capacity_in(n, a),
            flags: AVec::with_capacity_in(n, a),
            old: AVec::with_capacity_in(n, a),
            new: AVec::with_capacity_in(n, a),
            payload: AVec::with_capacity_in(len, a),
        }
    }
    fn push(&mut self, id: u16, k: Kind, old: Option<u64>, new: u64) {
        self.ids.push(id);
        self.types.push(k);
        self.flags.push(2 | u8::from(old.is_some()));
        self.old.push(old.unwrap_or_default());
        self.new.push(new);
    }
    fn extended(&mut self, id: u16, k: Kind, old: Option<&[u8]>, new: &[u8]) {
        let mut slot = |v: &[u8]| {
            let offset = self.payload.len();
            self.payload.extend_from_slice(v);
            offset as u64 | ((v.len() as u64) << 32)
        };
        let old = old.map(&mut slot);
        let new = slot(new);
        self.push(id, k, old, new)
    }
}
const NUMERIC: u8 = 0;
const MIXED: u8 = 1;
const ORDER: u8 = 2;
const BALANCE: u8 = 3;
const SPARSE: u8 = 4;
const REVERSE: u8 = 5;
const DUPLICATE: u8 = 6;
fn key(load: u8, n: u16, id: u16) -> u16 {
    match load {
        SPARSE => id * 4,
        REVERSE => n + 1 - id,
        DUPLICATE => id.div_ceil(2),
        _ => id,
    }
}

trait Layout<'a>: Sized {
    const WIDTH: usize;
    fn create(a: &'a Bump, n: usize, len: usize, load: u8) -> Result<Self>;
    fn add(&mut self, id: u16, load: u8, x: u64) -> Result<()>;
    fn scan<const MODE: u8>(&self);
    fn query(&self, id: u16) -> Result<u64>;
}

const META: u8 = 0;
const FULL: u8 = 1;
const NEW: u8 = 2;
const OLD: u8 = 3;
impl<'a> Layout<'a> for Pure<'a> {
    const WIDTH: usize = 20;
    fn create(a: &'a Bump, n: usize, len: usize, _: u8) -> Result<Self> {
        Ok(Self::new(a, n, len))
    }
    fn add(&mut self, id: u16, load: u8, x: u64) -> Result<()> {
        match (load, id % 4) {
            (MIXED, 1) => self.push(id, Kind::Bool, Some(0), 1),
            (MIXED, 2) => self.extended(id, Kind::Bytes, None, b"BTC"),
            (MIXED, 0) | (BALANCE, 0 | 2) => self.extended(
                id,
                Kind::I128,
                Some(&(-i128::from(x)).to_le_bytes()),
                &i128::from(x).to_le_bytes(),
            ),
            (BALANCE, _) => self.extended(
                id,
                Kind::U128,
                Some(&u128::from(x).to_le_bytes()),
                &u128::from(x + 1).to_le_bytes(),
            ),
            (ORDER, 0) => self.extended(id, Kind::Str, Some(b"open"), b"filled"),
            (ORDER, 3) => self.push(id, Kind::U32, Some(10), 0),
            _ => self.push(id, Kind::U64, Some(x), x + 1),
        }
        Ok(())
    }
    fn scan<const MODE: u8>(&self) {
        for i in 0..self.ids.len() {
            consume::<MODE>(
                self.ids[i],
                self.types[i],
                || (self.flags[i] & 1 != 0).then_some(self.old[i]),
                || (self.flags[i] & 2 != 0).then_some(self.new[i]),
            )
        }
    }
    fn query(&self, id: u16) -> Result<u64> {
        let i = self
            .ids
            .iter()
            .position(|&key| key == id)
            .ok_or("缺少字段")?;
        if self.types[i] != Kind::U64 || self.flags[i] & 2 == 0 {
            return Err("无效字段".into());
        }
        Ok(self.new[i])
    }
}
#[inline]
fn consume<const MODE: u8>(
    id: u16,
    k: Kind,
    old: impl FnOnce() -> Option<u64>,
    new: impl FnOnce() -> Option<u64>,
) {
    match MODE {
        META => {
            black_box((id, k));
        }
        NEW => {
            black_box((id, k, new()));
        }
        OLD => {
            black_box((id, k, old()));
        }
        _ => {
            black_box((id, k, old(), new()));
        }
    }
}

macro_rules! event_layout {
    ($ty:ident,$width:literal,$e:ident,$mode:ident,$scan:block)=>{
        impl<'a> Layout<'a> for $ty<'a>{
            const WIDTH:usize=$width;
            fn create(a:&'a Bump,n:usize,len:usize,load:u8)->Result<Self>{
                Ok(Self::new_updated_in(a,n,len,n as u64,n as u64-1,n as u64,1,load)?)
            }
            fn add(&mut self,id:u16,load:u8,x:u64)->Result<()>{
                match(load,id%4){
                    (MIXED,1)=>self.add_bool(id,Some(false),Some(true))?,
                    (MIXED,2)=>self.add_bytes(id,None,Some(b"BTC"))?,
                    (MIXED,0)|(BALANCE,0|2)=>self.add_i128(id,Some(-i128::from(x)),Some(i128::from(x)))?,
                    (BALANCE,_)=>self.add_u128(id,Some(u128::from(x)),Some(u128::from(x+1)))?,
                    (ORDER,0)=>self.add_str(id,Some("open"),Some("filled"))?,
                    (ORDER,3)=>self.add_u32(id,Some(10),Some(0))?,
                    _=>self.add_u64(id,Some(x),Some(x+1))?,
                }
                Ok(())
            }
            fn scan<const $mode:u8>(&self){let $e=self; $scan}
            fn query(&self,id:u16)->Result<u64>{ Ok(self.required_u64_field(id)?) }
        }
    }
}
event_layout!(Aos, 24, e, M, {
    for f in e.field_changes() {
        consume::<M>(f.field_id(), f.field_type(), || f.slots().0, || f.slots().1)
    }
});
event_layout!(Hybrid, 20, e, M, {
    match M {
        META => {
            for m in e.iter_metadata() {
                black_box((m.field_id(), m.field_type()));
            }
        }
        NEW => {
            for (m, v) in e.iter_new() {
                black_box((m.field_id(), m.field_type(), v));
            }
        }
        OLD => {
            for (m, v) in e.iter_old() {
                black_box((m.field_id(), m.field_type(), v));
            }
        }
        _ => {
            for f in e.iter() {
                let c = f.change;
                consume::<FULL>(c.field_id(), c.field_type(), || c.slots().0, || c.slots().1)
            }
        }
    }
});
fn capacity(load: u8, n: usize) -> usize {
    match load {
        MIXED => n / 4 * 35 + usize::from(n % 4 >= 2) * 3,
        ORDER => n / 4 * 10,
        BALANCE => n * 32,
        _ => 0,
    }
}
fn build<'a, T: Layout<'a>, const LOAD: u8>(a: &'a Bump) -> Result<AVec<'a, T>> {
    let mut events = AVec::with_capacity_in(EVENTS, a);
    for n in 1..=EVENTS {
        let mut e = T::create(a, n, capacity(LOAD, n), LOAD)?;
        for i in 1..=n as u16 {
            e.add(key(LOAD, n as u16, i), LOAD, n as u64 * 1000 + u64::from(i))?;
        }
        events.push(e);
    }
    Ok(events)
}
fn queries(load: u8) -> [u16; FIELDS] {
    let mut seed = 42u32;
    let mut ids = [0; FIELDS];
    let mut dst = ids.iter_mut();
    for n in 1..=EVENTS {
        for id in dst.by_ref().take(n) {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            *id = key(load, n as u16, (seed as usize % n + 1) as u16);
        }
    }
    ids
}
macro_rules! benchmark{
    ($ty:ident,$load:expr,$label:expr)=>{{
        let name=$label;
        let mut a=arena();
        profile(&format!("{name}_build"),||{a.reset();black_box(build::<$ty,$load>(&a)?);Ok(())})?;
        a.reset();
        let (events, used) = replay_profile::arena_phase("build_reuse", &a, || build::<$ty,$load>(&a))?;
        let header=size_of::<$ty>()*EVENTS;
        let fixed=$ty::WIDTH*FIELDS;
        let payload=(1..=EVENTS).map(|n|capacity($load,n)).sum::<usize>();
        let padding=used-header-fixed-payload;
        println!("{name} fixed_B={fixed} containers_B={header} payload_B={payload} alignment_B={padding} arena_used_B={used} arena_reserved_B={} batch_handle_B={}",a.allocated_bytes(),size_of::<AVec<$ty>>());
        if $load==NUMERIC{
            let ids=queries(NUMERIC);
            profile(&format!("{name}_random"),||{
                let mut it=ids.iter();
                for (i,e) in events.iter().enumerate(){
                    for &id in it.by_ref().take(i+1){black_box(e.query(id)?);}
                }
                Ok(())
            })?;
            for (mode,suffix) in [(META,"meta"),(FULL,"full"),(NEW,"new"),(OLD,"old")]{
                profile(&format!("{name}_{suffix}"),||{
                    for e in &events{match mode{META=>e.scan::<META>(),FULL=>e.scan::<FULL>(),NEW=>e.scan::<NEW>(),_=>e.scan::<OLD>()}}
                    Ok(())
                })?;
            }
        }else{
            profile(&format!("{name}_full"),||{for e in &events{e.scan::<FULL>()} Ok(())})?;
        }
    }}
}
macro_rules! codec {
    ($ty:ident,$name:literal) => {{
        let mut a = arena();
        let events = build::<$ty, NUMERIC>(&a)?;
        let mut ends = [0; EVENTS + 1];
        for (i, e) in events.iter().enumerate() {
            ends[i + 1] = ends[i] + e.encoded_len();
        }
        let mut bytes = vec![0; ends[EVENTS]];
        profile(concat!($name, "_encode"), || {
            for (e, w) in events.iter().zip(ends.windows(2)) {
                e.encode_into(&mut bytes[w[0]..w[1]])?;
            }
            black_box(&bytes);
            Ok(())
        })?;
        drop(events);
        let frames = || ends.windows(2).map(|w| &bytes[w[0]..w[1]]);
        profile(concat!($name, "_decode"), || {
            a.reset();
            let mut batch = AVec::with_capacity_in(EVENTS, &a);
            for input in frames() {
                batch.push($ty::decode_in(&a, input)?)
            }
            black_box(batch);
            Ok(())
        })?;
        profile(concat!($name, "_borrow"), || {
            for input in frames() {
                for f in $ty::view(input)?.iter() {
                    black_box(f.u64_values()?);
                }
            }
            Ok(())
        })?;
        if $name == "v4" {
            profile("v4_visit", || {
                for input in frames() {
                    Hybrid::visit_fields(input, |f| {
                        black_box(f.change.slots());
                    })?;
                }
                Ok(())
            })?;
        }
    }};
}
fn rkyv_codec() -> Result<()> {
    let a = arena();
    let events = build::<Hybrid, NUMERIC>(&a)?;
    let max_frame = events.iter().map(Hybrid::encoded_len).max().unwrap_or(0);
    let mut scratch = rkyv::util::AlignedVec::with_capacity(max_frame * 2 + 1024);
    profile("v4_rkyv_encode", || {
        for e in &events {
            black_box(e.encode_rkyv_into(&mut scratch)?);
            black_box(scratch.as_slice());
        }
        Ok(())
    })?;

    let mut archives = Vec::with_capacity(EVENTS);
    let mut archive_bytes = 0usize;
    for e in &events {
        let mut bytes = rkyv::util::AlignedVec::with_capacity(e.encoded_len() * 2 + 1024);
        archive_bytes += e.encode_rkyv_into(&mut bytes)?;
        archives.push(bytes);
    }
    println!("v4_rkyv archive_B={archive_bytes}");
    profile("v4_rkyv_access", || {
        for bytes in &archives {
            let view = Hybrid::rkyv_view(bytes.as_slice())
                .map_err(|_| "rkyv archive validation failed")?;
            black_box((view.lsn, view.metadata.len(), view.payload.len()));
        }
        Ok(())
    })
}
fn index<const LOAD: u8>(name: &str) -> Result<()> {
    let a = arena();
    let events = build::<Hybrid, LOAD>(&a)?;
    let ids = queries(LOAD);
    let width = if LOAD == SPARSE { 401 } else { 101 };
    let mut slots = vec![0u32; width * EVENTS];
    profile(&format!("{name}_direct"), || {
        let mut it = ids.iter();
        for e in &events {
            for &id in it.by_ref().take(e.field_change_count()) {
                black_box(e.field(id).ok_or("缺少字段")?.change.slots());
            }
        }
        Ok(())
    })?;
    profile(&format!("{name}_index_build"), || {
        for (e, row) in events.iter().zip(slots.chunks_exact_mut(width)) {
            black_box(e.index_in(row)?);
        }
        Ok(())
    })?;
    profile(&format!("{name}_index_both"), || {
        let mut it = ids.iter();
        for (e, row) in events.iter().zip(slots.chunks_exact_mut(width)) {
            let idx = e.index_in(row)?;
            for &id in it.by_ref().take(e.field_change_count()) {
                black_box(idx.field(id).ok_or("缺少索引")?.change.slots());
            }
        }
        Ok(())
    })?;
    let mut indexes = AVec::with_capacity_in(EVENTS, &a);
    for (e, row) in events.iter().zip(slots.chunks_exact_mut(width)) {
        indexes.push(e.index_in(row)?);
    }
    profile(&format!("{name}_index_query"), || {
        let mut it = ids.iter();
        for (i, idx) in indexes.iter().enumerate() {
            for &id in it.by_ref().take(i + 1) {
                black_box(idx.field(id).ok_or("缺少索引")?.change.slots());
            }
        }
        Ok(())
    })
}
macro_rules! compare {
    ($load:ident,$name:literal) => {{
        benchmark!(Aos, $load, concat!("v3_", $name));
        benchmark!(Pure, $load, concat!("pure_", $name));
        benchmark!(Hybrid, $load, concat!("v4_", $name));
    }};
}
fn main() -> Result<()> {
    for round in 1..=5 {
        println!("round={round}");
        compare!(NUMERIC, "numeric");
        compare!(MIXED, "mixed");
        compare!(ORDER, "order");
        compare!(BALANCE, "balance");
        codec!(Aos, "v3");
        codec!(Hybrid, "v4");
        rkyv_codec()?;
        index::<NUMERIC>("dense")?;
        index::<SPARSE>("sparse")?;
        index::<REVERSE>("reverse")?;
        index::<DUPLICATE>("duplicate")?;
    }
    Ok(())
}
