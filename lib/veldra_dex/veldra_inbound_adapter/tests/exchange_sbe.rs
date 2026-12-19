#![allow(
    clippy::arithmetic_side_effects,
    clippy::disallowed_methods,
    clippy::expect_used,
    clippy::indexing_slicing
)]

use example_veldra_inbound_adapter::bootstrap::Internet::exchange_v3::{
    CancelStatusWire, CommonRequestView, ExchangeOutcome, ExchangeRequestV2, FilledOrderStatusWire,
    OrderStatusWire, RestingOrderStatusWire, StatusBatch, handle_exchange_v2,
};
use example_veldra_inbound_adapter::bootstrap::co_lo::trade::sbe::frame::{
    FrameDecoder, FrameError, encode_frame,
};
use example_veldra_inbound_adapter::bootstrap::co_lo::trade::sbe::generated::{
    MessageHeader, RequestTemplate,
};
use example_veldra_inbound_adapter::bootstrap::co_lo::trade::sbe::{
    MAX_FRAME_LEN, SbeRequestView, encode_outcome, encode_request, handle_sbe_request,
};
use serde_json::{Value, json};

fn common() -> CommonRequestView<'static> {
    CommonRequestView {
        nonce: 1_710_000_000_000,
        signature_r: "0x1111111111111111111111111111111111111111111111111111111111111111",
        signature_s: "0x2222222222222222222222222222222222222222222222222222222222222222",
        signature_v: 27,
        vault_address: None,
        expires_after: None,
    }
}

fn json_request(action: Value) -> ExchangeRequestV2 {
    serde_json::from_value(json!({
        "action": action,
        "nonce": common().nonce,
        "signature": {
            "r": common().signature_r,
            "s": common().signature_s,
            "v": common().signature_v
        }
    }))
    .expect("valid JSON fixture")
}

fn assert_parity(template: RequestTemplate, count: u32, action: Value) {
    let sbe = encode_request(template, common(), count).expect("SBE request encodes");
    let json = json_request(action);
    let sbe_outcome = handle_sbe_request(&sbe).expect("SBE handler succeeds");
    let json_outcome = handle_exchange_v2(&json).expect("JSON handler succeeds");
    assert_eq!(sbe_outcome, json_outcome);
}

#[test]
fn all_35_templates_round_trip_without_action_allocation() {
    for template_id in 1..=35_u16 {
        let template = RequestTemplate::try_from(template_id).expect("registered template");
        let encoded = encode_request(template, common(), 3).expect("request encodes");
        let decoded = SbeRequestView::decode(&encoded).expect("request decodes");
        assert_eq!(decoded.template(), template);
        assert_eq!(decoded.action_count(), 3);
        assert_eq!(
            MessageHeader::decode(&encoded).expect("header"),
            MessageHeader {
                block_length: 22,
                template_id,
                schema_id: 4100,
                version: 1,
            }
        );
    }
}

#[test]
fn json_and_sbe_views_produce_the_same_outcomes() {
    assert_parity(RequestTemplate::Noop, 0, json!({"type":"noop"}));
    assert_parity(
        RequestTemplate::Order,
        2,
        json!({"type":"order","orders":[
            {"a":1,"b":true,"p":"1","s":"1","r":false,"t":{"limit":{"tif":"Gtc"},"trigger":null},"c":null},
            {"a":1,"b":true,"p":"1","s":"1","r":false,"t":{"limit":{"tif":"Gtc"},"trigger":null},"c":null}
        ],"grouping":"na","builder":null}),
    );
    assert_parity(
        RequestTemplate::Cancel,
        2,
        json!({"type":"cancel","cancels":[{"a":1,"o":1},{"a":1,"o":2}]}),
    );
    assert_parity(
        RequestTemplate::CancelByCloid,
        1,
        json!({"type":"cancelByCloid","cancels":[{"asset":1,"cloid":"0x01"}]}),
    );
    assert_parity(
        RequestTemplate::Modify,
        0,
        json!({"type":"modify","oid":1,"order":{"a":1,"b":true,"p":"1","s":"1","r":false,"t":{"limit":{"tif":"Gtc"},"trigger":null},"c":null},"a":true}),
    );
    assert_parity(
        RequestTemplate::BatchModify,
        0,
        json!({"type":"batchModify","modifies":[],"a":true}),
    );
    assert_parity(
        RequestTemplate::TwapCancel,
        0,
        json!({"type":"twapCancel","a":1,"t":1}),
    );
    assert_parity(
        RequestTemplate::TwapOrder,
        0,
        json!({"type":"twapOrder","twap":{"a":1,"b":true,"s":"1","r":false,"m":5,"t":false}}),
    );
}

#[test]
fn fragmented_and_coalesced_frames_preserve_pipeline_ids() {
    let first = encode_frame(7, b"first").expect("frame");
    let second = encode_frame(8, b"second").expect("frame");
    let split = first.len() / 2;
    let mut decoder = FrameDecoder::default();
    assert!(decoder.push(&first[..split]).expect("fragment").is_empty());

    let mut tail = first[split..].to_vec();
    tail.extend_from_slice(&second);
    let frames = decoder.push(&tail).expect("coalesced frames");
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0].request_id, 7);
    assert_eq!(frames[0].payload, b"first");
    assert_eq!(frames[1].request_id, 8);
    assert_eq!(frames[1].payload, b"second");
    assert_eq!(decoder.finish(), Ok(()));
}

#[test]
fn oversized_and_truncated_frames_are_rejected() {
    let mut oversized = Vec::new();
    oversized.extend_from_slice(
        &u32::try_from(MAX_FRAME_LEN + 1)
            .expect("limit fits u32")
            .to_le_bytes(),
    );
    let error = FrameDecoder::default()
        .push(&oversized)
        .expect_err("oversized frame");
    assert_eq!(error, FrameError::TooLarge(MAX_FRAME_LEN + 1));

    let frame = encode_frame(9, b"truncated").expect("frame");
    let mut decoder = FrameDecoder::default();
    assert!(
        decoder
            .push(&frame[..frame.len() - 1])
            .expect("partial frame")
            .is_empty()
    );
    assert!(matches!(decoder.finish(), Err(FrameError::TooShort(_))));
}

#[test]
fn complete_invalid_sbe_message_returns_a_protocol_error() {
    let encoded = encode_request(RequestTemplate::Noop, common(), 0).expect("request");
    let truncated = &encoded[..encoded.len() - 1];
    assert!(handle_sbe_request(truncated).is_err());
    assert_eq!(
        handle_sbe_request(&encoded).expect("valid request"),
        ExchangeOutcome::Default
    );
}

#[test]
fn per_item_executor_outcomes_encode_as_status_groups() {
    let order = ExchangeOutcome::Order {
        statuses: StatusBatch::Items(vec![
            OrderStatusWire::Resting {
                resting: RestingOrderStatusWire { oid: 7 },
            },
            OrderStatusWire::Filled {
                filled: FilledOrderStatusWire {
                    total_sz: "2.5".to_owned(),
                    avg_px: "101.25".to_owned(),
                    oid: 8,
                },
            },
            OrderStatusWire::Error {
                error: "rejected".to_owned(),
            },
        ]),
    };
    let encoded = encode_outcome(&order).expect("order outcome encodes");
    assert_eq!(
        MessageHeader::decode(&encoded).expect("header").template_id,
        102
    );
    assert_eq!(&encoded[8..14], &[9, 0, 3, 0, 0, 0]);
    assert_eq!(encoded[14], 0);

    let cancel = ExchangeOutcome::Cancel {
        statuses: StatusBatch::Items(vec![
            CancelStatusWire::Success("success"),
            CancelStatusWire::Error {
                error: "not found".to_owned(),
            },
        ]),
    };
    let encoded = encode_outcome(&cancel).expect("cancel outcome encodes");
    assert_eq!(
        MessageHeader::decode(&encoded).expect("header").template_id,
        103
    );
    assert_eq!(&encoded[8..14], &[1, 0, 2, 0, 0, 0]);
    assert_eq!(encoded[14], 0);
}
