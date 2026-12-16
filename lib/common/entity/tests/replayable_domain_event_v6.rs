#![allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
use bumpalo::Bump;
use entity::harness::alloc_guard::{AllocationProbe, Guard};
use entity::{ReplayErrorV6 as E, ReplayableDomainEventV6 as Event};
use rkyv::util::AlignedVec;
#[global_allocator]
static GLOBAL: Guard = Guard;
type Test = Result<(), E>;

#[test]
fn round_trip_and_borrow_columns() -> Test {
    let a = Bump::new();
    let mut e = Event::new_at_in(&a, 9, 80, 1, 2, 3, 4, 5, 6, 7, 8, 9, 1)?;
    e.domain_event_type = 10;
    e.add_bool(1, Some(false), Some(true))?;
    e.add_u32(2, Some(u32::MAX), Some(0))?;
    e.add_u64(3, Some(0), Some(u64::MAX))?;
    e.add_i32(4, Some(i32::MIN), Some(i32::MAX))?;
    e.add_i64(5, Some(i64::MAX), Some(i64::MIN))?;
    e.add_u128(6, Some(0), Some(u128::MAX))?;
    e.add_i128(7, Some(i128::MIN), Some(i128::MAX))?;
    e.add_str(8, Some(""), Some("成交"))?;
    e.add_bytes(9, Some(&[]), Some(&[0, 255]))?;
    let buf = e.encode()?;
    let v = Event::view(&buf)?;
    assert_eq!(
        (v.domain_event_type, v.t, v.p, v.entity_type),
        (10, 1, 2, 9)
    );
    assert_eq!(
        (
            v.logical_ts.to_native(),
            v.previous_lsn.to_native(),
            v.previous_command_index.to_native(),
            v.lsn.to_native(),
            v.command_index.to_native(),
            v.entity_id.to_native()
        ),
        (3, 4, 5, 6, 7, 8)
    );
    assert!(v.is_updated() && v.verify_version(4) && !v.verify_version(6));
    assert!(v.is_dense() && e.is_dense());
    assert_eq!(v.field_change_count(), 9);
    assert!(v.field(0).is_none() && v.field(10).is_none());
    assert!(v.iter_metadata().eq(e.iter_metadata()));
    assert!(v.iter_new().eq(e.iter_new()));
    assert!(v.iter_old().rev().eq(e.iter_old().rev()));
    assert_eq!(&v.payload()[32..48], &i128::MIN.to_le_bytes());
    macro_rules! pair {
        ($id:literal,$read:ident,$required:ident,$old:expr,$new:expr) => {
            assert_eq!(
                e.field($id).ok_or(E::MissingField($id))?.$read()?,
                (Some($old), Some($new))
            );
            assert_eq!(
                v.field($id).ok_or(E::MissingField($id))?.$read()?,
                (Some($old), Some($new))
            );
            assert_eq!(v.$required($id)?, $new);
        };
    }
    pair!(1, bool_values, required_bool_field, false, true);
    pair!(2, u32_values, required_u32_field, u32::MAX, 0);
    pair!(3, u64_values, required_u64_field, 0, u64::MAX);
    pair!(4, i32_values, required_i32_field, i32::MIN, i32::MAX);
    pair!(5, i64_values, required_i64_field, i64::MAX, i64::MIN);
    pair!(6, u128_values, required_u128_field, 0, u128::MAX);
    pair!(7, i128_values, required_i128_field, i128::MIN, i128::MAX);
    pair!(8, str_values, required_str_field, "", "成交");
    pair!(
        9,
        bytes_values,
        required_bytes_field,
        &[][..],
        &[0, 255][..]
    );
    for ptr in [
        v.required_str_field(8)?.as_ptr(),
        v.required_bytes_field(9)?.as_ptr(),
        v.metadata().as_ptr().cast(),
        v.old_values().as_ptr().cast(),
        v.new_values().as_ptr().cast(),
    ] {
        assert!(buf.as_ptr_range().contains(&ptr));
    }
    Ok(())
}

#[test]
fn sparse_first_match_and_presence() -> Test {
    let a = Bump::new();
    let mut e = Event::new_deleted_in(&a, 5, 0, 1, 2, 3, 4, 5)?;
    e.add_u64(9, None, Some(0))?;
    e.add_u64(9, Some(0), Some(1))?;
    e.add_str(1, Some(""), None)?;
    e.add_bool(2, None, None)?;
    e.add_bytes(u16::MAX, None, Some(&[]))?;
    let buf = e.encode()?;
    let v = Event::view(&buf)?;
    macro_rules! check {
        ($x:ident) => {{
            assert!($x.is_deleted() && !$x.is_dense());
            assert_eq!($x.required_u64_field(9)?, 0);
            assert_eq!($x.required_bytes_field(u16::MAX)?, &[] as &[u8]);
            assert!(matches!($x.required_str_field(1), Err(E::NullValue(1))));
            assert!(matches!($x.required_bool_field(2), Err(E::NullValue(2))));
            assert!(matches!(
                $x.required_bool_field(9),
                Err(E::TypeMismatch { .. })
            ));
            assert!(matches!($x.required_bool_field(3), Err(E::MissingField(3))));
            assert!(matches!($x.index_in(&mut [0; 10]), Err(E::IndexCapacity)));
            let slots = a.alloc_slice_fill_copy(65536, 0u32);
            let index = $x.index_in(slots)?;
            assert_eq!(
                index.field(9).ok_or(E::MissingField(9))?.u64_values()?,
                (None, Some(0))
            );
            assert!(index.field(3).is_none() && index.field(u16::MAX).is_some());
        }};
    }
    check!(e);
    check!(v);
    Ok(())
}

#[test]
fn failed_append_preserves_all_columns() -> Test {
    let a = Bump::new();
    assert!(matches!(
        Event::new_created_in(&a, usize::MAX, 0, 0, 0, 0),
        Err(E::Overflow)
    ));
    let mut e = Event::new_created_in(&a, 2, 17, 0, 0, 0)?;
    e.add_str(1, None, Some("a"))?;
    let before = e.encode()?;
    assert!(Event::view(&before)?.is_created());
    assert!(matches!(e.add_u64(0, None, None), Err(E::InvalidId)));
    assert!(matches!(
        e.add_str(5, Some("1234567890123456"), Some("x")),
        Err(E::PayloadCapacity)
    ));
    assert!(matches!(
        e.add_i128(4, Some(-1), Some(0)),
        Err(E::PayloadCapacity)
    ));
    assert_eq!(&before[..], &e.encode()?[..]);
    assert!(e.is_dense());
    e.add_i128(2, None, Some(-1))?;
    let full = e.encode()?;
    assert!(matches!(
        e.add_bytes(3, None, Some(&[])),
        Err(E::FieldCapacity)
    ));
    assert_eq!(&full[..], &e.encode()?[..]);
    Ok(())
}

#[test]
fn reject_corruption() -> Test {
    let a = Bump::new();
    let mut e = Event::new_created_in(&a, 4, 17, 0, 0, 0)?;
    e.add_str(1, None, Some("a"))?;
    e.add_bool(2, None, Some(true))?;
    e.add_u32(3, None, Some(1))?;
    e.add_i128(4, None, Some(-1))?;
    let buf = e.encode()?;
    for n in 0..buf.len() {
        assert!(Event::view(&buf[..n]).is_err());
    }
    let v = Event::view(&buf)?;
    let offset = |p: *const u8| p as usize - buf.as_ptr() as usize;
    let m = &v.metadata()[0];
    let mut bad = buf.clone();
    for (pos, value) in [
        (offset(v.magic.as_ptr()), 0),
        (offset(&v.change_type), 3),
        (offset(std::ptr::from_ref(&m.field_id).cast()), 0),
        (offset(std::ptr::from_ref(&m.field_type).cast()), 255),
        (offset(&m.flags), 4),
        (offset(v.payload().as_ptr()), 255),
        (offset(v.old_values().as_ptr().cast()), 1),
        (offset(v.new_values().as_ptr().cast()), 255),
        (offset(std::ptr::from_ref(&v.new_values()[1]).cast()), 2),
        (offset(std::ptr::from_ref(&v.new_values()[2]).cast()) + 4, 1),
        (
            offset(std::ptr::from_ref(&v.new_values()[3]).cast()) + 4,
            15,
        ),
    ] {
        bad[pos] = value;
        assert!(Event::view(&bad).is_err(), "offset {pos}");
        bad[pos] = buf[pos];
    }
    let mut projection = e.archive_projection();
    projection.old_values = &[];
    let short = rkyv::to_bytes::<rkyv::rancor::Error>(&projection)?;
    assert!(matches!(Event::view(&short), Err(E::InvalidLength)));
    Ok(())
}

#[test]
fn preallocated_hot_paths() -> Test {
    AllocationProbe::assert_installed();
    let a = Bump::with_capacity(4096);
    let mut buf = AlignedVec::with_capacity(4096);
    let ptr = buf.as_ptr();
    let (event, stats) = AllocationProbe::measure(|| {
        let mut e = Event::new_updated_in(&a, 3, 128, 1000, 100, 101, 10001, 1)?;
        e.add_u64(1, Some(100), Some(60))?;
        e.add_str(2, Some("OPEN"), Some("PARTIALLY_FILLED"))?;
        e.add_i128(3, None, Some(-1))?;
        assert_eq!(e.required_u64_field(1)?, 60);
        assert_eq!(e.iter_new().next().map(|p| p.1), Some(Some(60)));
        assert_eq!(e.iter_old().next_back().map(|p| p.1), Some(None));
        Ok::<_, E>(e)
    });
    let event = event?;
    assert!(stats.is_zero(), "{stats:?}");
    let (len, encoding) = AllocationProbe::measure(|| event.encode_into(&mut buf));
    assert_eq!(len?, buf.len());
    assert_eq!(ptr, buf.as_ptr());
    assert_eq!(encoding.realloc_count, 0, "{encoding:?}");
    let (result, stats) = AllocationProbe::measure(|| {
        let v = Event::view(&buf)?;
        assert_eq!(v.required_str_field(2)?, "PARTIALLY_FILLED");
        assert!(v.index_in(&mut [0; 4])?.field(3).is_some());
        assert!(v.iter_new().eq(event.iter_new()));
        assert!(v.iter_old().rev().eq(event.iter_old().rev()));
        Ok::<_, E>(())
    });
    result?;
    assert!(stats.is_zero(), "{stats:?}");
    Ok(())
}
