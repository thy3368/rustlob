use common_entity::fsm_v2::Fsm;
use common_entity::harness::alloc_guard::{self, Guard};
use common_entity::{LogEntrySequencer, ReplayableDomainEvent, TrackDiff};
use example_core_entity::entity::account::coin::Coin;
use example_core_entity::entity::account::symbol::Symbol;
use example_core_entity::entity::common::OrderBase;
use example_core_entity::{
    Cloid, OrderGroupRelation, OrderSide, OrderTif, PartyId, SpotOrderStatus, SpotOrderV7,
    SpotOrderV7Command,
};
use rust_decimal::Decimal;

#[global_allocator]
static GLOBAL: Guard = Guard;

#[test]
fn all_legal_transitions_reuse_preallocated_entity_and_event_buffers() {
    alloc_guard::enable();

    run_case(pending_order(), SpotOrderV7Command::Freeze, 2);
    run_case(
        open_order(OrderTif::Gtc),
        SpotOrderV7Command::MatchedAsTaker {
            filled_size: Decimal::from(2),
            quote_notional: Decimal::from(200),
            quote_fee: Decimal::ONE,
        },
        3,
    );
    run_case(
        open_order(OrderTif::Gtc),
        SpotOrderV7Command::MatchedAsMaker {
            filled_size: Decimal::from(2),
            quote_notional: Decimal::from(200),
            quote_fee: Decimal::ONE,
        },
        4,
    );
    run_case(
        open_order(OrderTif::Alo),
        SpotOrderV7Command::RejectedAsTaker,
        5,
    );
    run_case(
        open_order(OrderTif::Gtc),
        SpotOrderV7Command::Modify {
            price: Decimal::from(120),
            size: Decimal::from(12),
            tif: Some(OrderTif::Ioc),
            cloid: Some(Cloid::parse("0x00000000000000000000000000000002").unwrap()),
        },
        6,
    );
    run_case(open_order(OrderTif::Gtc), SpotOrderV7Command::Cancel, 7);

    alloc_guard::disable();
}

fn run_case(source: SpotOrderV7, payload: SpotOrderV7Command, event_type: u8) {
    let unchanged = source.clone();
    let command = LogEntrySequencer::from_metadata_with_topic_at(
        7,
        8,
        11,
        3,
        99,
        123,
        common_entity::PartyId::new("non-empty-owner").unwrap(),
        payload,
    );
    let mut after = source.clone();
    let mut event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
    event.field_changes.reserve(SpotOrderV7::MAX_FIELD_CHANGES);

    common_entity::assert_zero_alloc!({
        source
            .transition_into(command, &mut after, &mut event)
            .expect("预分配 transition 应成功")
    });

    assert_eq!(source, unchanged);
    assert_ne!(after, source);
    assert_eq!(event.domain_event_type, event_type);
    assert_eq!((event.t, event.p), (7, 8));
    assert_eq!((event.lsn, event.command_index), (11, 3));
    assert_eq!(event.logical_ts, 99);
    assert_eq!((event.previous_lsn, event.previous_command_index), (10, 0));
}

fn pending_order() -> SpotOrderV7 {
    SpotOrderV7::from_record(base_order(SpotOrderStatus::Pending, OrderTif::Gtc))
        .expect("pending fixture 应有效")
}

fn open_order(tif: OrderTif) -> SpotOrderV7 {
    SpotOrderV7::from_record(base_order(SpotOrderStatus::Open, tif)).expect("open fixture 应有效")
}

fn base_order(status: SpotOrderStatus, tif: OrderTif) -> OrderBase {
    OrderBase {
        owner: PartyId::new("non-empty-owner").unwrap(),
        order_id: 42,
        symbol: Symbol::new(1, Coin::BTC, Coin::USDT),
        side: OrderSide::Buy,
        limit_px: Decimal::from(100),
        size: Decimal::from(10),
        orig_size: Decimal::from(10),
        tif,
        group_relation: OrderGroupRelation::Standalone,
        status,
        buy_quote_principal_frozen: if status == SpotOrderStatus::Pending {
            Decimal::ZERO
        } else {
            Decimal::from(1_000)
        },
        buy_quote_fee_reserve_bps: 100,
        buy_quote_fee_reserve_frozen: if status == SpotOrderStatus::Pending {
            Decimal::ZERO
        } else {
            Decimal::from(10)
        },
        cloid: Some(Cloid::parse("0x00000000000000000000000000000001").unwrap()),
        created_at: 5,
        updated_at: 6,
        lsn: 10,
        ..OrderBase::default()
    }
}
