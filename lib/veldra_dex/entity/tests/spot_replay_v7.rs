use common_entity::fsm_v4::FsmV4;
use common_entity::{
    Bump, EntityChangeTypeV7, EntityEventV7, LogEntryMetadata, PartyId,
    ReplayableDomainEventV7 as Event,
};
use example_core_entity::account::coin::Coin;
use example_core_entity::account::symbol::Symbol;
use example_core_entity::common::OrderBase;
use example_core_entity::{SpotOrderStatus, SpotOrderV7};
use lob_repo_v2::imp::lob_btree::LocalLobBtree;
use lob_repo_v2::lob::AssetLobV2;
use rust_decimal::Decimal;

#[test]
fn replay_same_lsn_create_update_delete() -> Result<(), Box<dyn std::error::Error>> {
    assert_eq!(SpotOrderV7::FIELD_COUNT, 30);
    let owner = PartyId::new("alice")?;
    let symbol = Symbol::new(3, Coin::BTC, Coin::USDT);
    let metadata = |index| LogEntryMetadata::new_at(4, 5, 11, index, 30, 1, owner);
    let record = OrderBase {
        owner,
        symbol,
        order_id: 42,
        trigger: example_core_entity::common::OrderTrigger::TakeProfit,
        trigger_px: Some(Decimal::new(12000, 2)),
        group_relation:
            example_core_entity::common::order_primitives::OrderGroupRelation::NormalTpslChild {
                parent_order_id: u64::MAX,
            },
        cloid: Some(common_entity::Cloid::from_bytes([7; 16])),
        lsn: 11,
        limit_px: Decimal::new(10025, 2),
        size: Decimal::ONE,
        orig_size: Decimal::ONE,
        status: SpotOrderStatus::Pending,
        ..OrderBase::default()
    };
    let before = SpotOrderV7::from_record_at(record, 2)?;
    let arena = Bump::with_capacity(8192);
    let (canceled, event) = before.transition(
        common_entity::LogEntrySequencer::from_entry_metadata(
            metadata(3),
            example_core_entity::SpotOrderV7Command::Cancel,
        ),
        &arena,
    )?;
    let mut replay = LocalLobBtree::<SpotOrderV7>::new(symbol);
    replay.replay_event(&Event::view(
        &before.create_event(&arena, &metadata(2))?.encode()?,
    )?)?;
    replay.replay_event(&Event::view(&event.encode()?)?)?;
    assert_eq!(replay.order(42), Some(&canceled));
    let after = SpotOrderV7::from_record_at(
        OrderBase {
            status: SpotOrderStatus::Canceled,
            cloid: None,
            ..record
        },
        3,
    )?;
    let (created, updated, deleted) = {
        let arena = Bump::new();
        let created = before.create_event(&arena, &metadata(2))?.encode()?;
        let updated = after
            .update_event(&arena, &before, &metadata(3))?
            .encode()?;
        let mut deleted = Event::slot(&arena, 0);
        deleted.reset_header(&after, &metadata(4), EntityChangeTypeV7::Deleted);
        (created, updated, deleted.encode()?)
    };
    let mut book = LocalLobBtree::<SpotOrderV7>::new(symbol);
    book.replay_event(&Event::view(&created)?)?;
    assert_eq!(book.order(42), Some(&before));
    assert!(book.replay_event(&Event::view(&deleted)?).is_err());
    book.replay_event(&Event::view(&updated)?)?;
    assert_eq!(book.order(42), Some(&after));
    assert!(book.replay_event(&Event::view(&updated)?).is_err());
    book.replay_event(&Event::view(&deleted)?)?;
    assert_eq!(book.order(42), None);
    Ok(())
}
