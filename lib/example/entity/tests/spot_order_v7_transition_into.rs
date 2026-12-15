use common_entity::fsm_v2::Fsm;
use common_entity::harness::alloc_guard::{self, Guard};
use common_entity::{Entity, LogEntrySequencer, ReplayFieldChange, ReplayableDomainEvent};
use example_core_entity::entity::account::coin::Coin;
use example_core_entity::entity::account::symbol::Symbol;
use example_core_entity::entity::common::OrderBase;
use example_core_entity::{
    OrderGroupRelation, OrderSide, OrderTif, PartyId, SpotOrderStatus, SpotOrderV7,
    SpotOrderV7Command,
};
use rust_decimal::Decimal;

#[global_allocator]
static GLOBAL: Guard = Guard;

#[test]
fn all_legal_transitions_reuse_preallocated_entity_and_event_buffers() {
    alloc_guard::enable();

    first_replay_event_uses_inline_storage();
    replay_event_history_spills_without_changing_order();
    cleared_spilled_replay_event_storage_is_reused();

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
            cloid: Some("replacement-client-order-id".to_owned()),
        },
        6,
    );
    run_case(open_order(OrderTif::Gtc), SpotOrderV7Command::Cancel, 7);

    alloc_guard::disable();
}

fn first_replay_event_uses_inline_storage() {
    let mut order = pending_order();
    let event = replay_event(1);

    common_entity::assert_zero_alloc!(order.append_event(event));

    assert_eq!(order.replay_events().len(), 1);
    assert_eq!(
        order.replay_events().first().map(|event| event.lsn),
        Some(1)
    );
}

fn replay_event_history_spills_without_changing_order() {
    let mut order = pending_order();

    order.append_event(replay_event(1));
    order.append_event(replay_event(2));
    order.append_event(replay_event(3));

    let lsns: Vec<_> = order
        .replay_events()
        .iter()
        .map(|event| event.lsn)
        .collect();
    assert_eq!(lsns, vec![1, 2, 3]);
}

fn cleared_spilled_replay_event_storage_is_reused() {
    let mut order = pending_order();
    order.append_event(replay_event(1));
    order.append_event(replay_event(2));
    order.clear_replay_events();
    let first = replay_event(3);
    let second = replay_event(4);

    common_entity::assert_zero_alloc!({
        order.append_event(first);
        order.append_event(second);
    });

    let lsns: Vec<_> = order
        .replay_events()
        .iter()
        .map(|event| event.lsn)
        .collect();
    assert_eq!(lsns, vec![3, 4]);
}

fn run_case(mut source: SpotOrderV7, payload: SpotOrderV7Command, event_type: u8) {
    let mut historical_event = replay_event(9);
    historical_event.add_field_change(ReplayFieldChange::new(
        ReplayFieldChange::field_name_from_str("status"),
        b"Pending",
        b"Open",
        0,
    ));
    source.append_event(historical_event);
    let unchanged = source.clone();
    let command = LogEntrySequencer::from_metadata_with_topic_at(
        7,
        8,
        11,
        3,
        99,
        123,
        "non-empty-owner".to_owned(),
        payload,
    );
    let (mut expected, expected_buffer) = source.prepare_transition_buffers();
    source
        .transition_into(command.clone(), &mut expected, expected_buffer)
        .expect("普通 transition 应成功");
    let expected_event = expected
        .replay_events()
        .last()
        .expect("普通 transition 应追加 replay event")
        .clone();
    let (mut after, event) = source.prepare_transition_buffers();

    common_entity::assert_zero_alloc!({
        source
            .transition_into(command, &mut after, event)
            .expect("预分配 transition 应成功")
    });

    assert_eq!(source, unchanged);
    assert_eq!(after, expected);
    let actual_event = after
        .replay_events()
        .last()
        .expect("预分配 transition 应追加 replay event");
    assert_eq!(actual_event, &expected_event);
    assert_eq!(actual_event.domain_event_type, event_type);
    assert_eq!((actual_event.t, actual_event.p), (7, 8));
    assert_eq!((actual_event.lsn, actual_event.command_index), (11, 3));
    assert_eq!(actual_event.logical_ts, 99);
    assert_eq!(
        (
            actual_event.previous_lsn,
            actual_event.previous_command_index
        ),
        (10, 0)
    );
}

fn replay_event(lsn: u64) -> ReplayableDomainEvent {
    ReplayableDomainEvent::new_at(1, 2, 9, 0, 0, lsn, 1, 42, 16, 1)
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
        owner: PartyId("non-empty-owner".to_owned()),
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
        cloid: Some("existing-client-order-id".to_owned()),
        created_at: 5,
        updated_at: 6,
        lsn: 10,
        ..OrderBase::default()
    }
}
