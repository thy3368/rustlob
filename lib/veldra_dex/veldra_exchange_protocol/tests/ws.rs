#![allow(
    clippy::disallowed_methods,
    reason = "协议 fixture 测试通过断言定位无法反序列化的输入"
)]

use serde_json::Value;
use veldra_exchange_protocol::{WsEvent, WsSubscription};

#[test]
fn fixture_subscriptions_round_trip() {
    let rows: Vec<Value> = serde_json::from_str(include_str!(
        "../../veldra_api_gateway/fixtures/ws/subscriptions.json"
    ))
    .unwrap();
    assert_eq!(rows.len(), 28);
    for row in rows {
        let value: WsSubscription = serde_json::from_value(row.clone()).unwrap();
        assert_eq!(serde_json::to_value(value).unwrap(), row);
    }
}

#[test]
fn events_discriminate_l2_forms_and_preserve_unknown_frames() {
    let snapshot = WsEvent::from_wire(serde_json::json!({
        "channel":"l2","data":{"s":{"coin":"BTC","time":0,"levels":[[],[]]}}
    }))
    .unwrap();
    assert!(matches!(snapshot, WsEvent::L2Snapshot(_)));
    let plain = WsEvent::from_wire(serde_json::json!({
        "channel":"l2","data":{"u":{"c":"BTC","t":0,"l":[[],[]],"r":[[],[]]}}
    }))
    .unwrap();
    assert!(matches!(plain, WsEvent::L2Increment(_)));
    let compressed = WsEvent::from_wire(serde_json::json!({
        "channel":"l2","data":{"c":"encoded"}
    }))
    .unwrap();
    assert!(matches!(compressed, WsEvent::L2CompressedIncrement(_)));
    let unknown_wire = serde_json::json!({
        "channel":"futureChannel","data":{"value":1},"extension":true
    });
    let unknown = WsEvent::from_wire(unknown_wire.clone()).unwrap();
    assert!(matches!(
        unknown,
        WsEvent::Unknown { raw, .. } if raw == unknown_wire
    ));
    assert_eq!(
        WsEvent::from_wire(serde_json::json!({
            "channel":"userEvents","data":{}
        }))
        .unwrap()
        .channel(),
        "user"
    );
    assert_eq!(
        WsEvent::from_wire(serde_json::json!({
            "channel":"activeSpotAssetCtx","data":{}
        }))
        .unwrap()
        .channel(),
        "activeAssetCtx"
    );
}

#[test]
fn every_known_channel_maps_to_its_event_variant() {
    let null = serde_json::Value::Null;
    let empty_book = veldra_exchange_protocol::L2BookResponse {
        coin: "".into(),
        time: veldra_exchange_protocol::TimestampMs(0),
        levels: [Vec::new(), Vec::new()],
    };
    let empty_bbo = veldra_exchange_protocol::WsBbo {
        coin: "".into(),
        time: 0,
        bbo: [None, None],
    };
    let cases = [
        (
            "allMids",
            WsEvent::AllMids(veldra_exchange_protocol::WsAllMids {
                mids: Default::default(),
            }),
        ),
        ("l2Book", WsEvent::L2Book(empty_book.clone())),
        ("trades", WsEvent::Trades(Vec::new())),
        ("bbo", WsEvent::Bbo(empty_bbo)),
        ("candle", WsEvent::Candle(Vec::new())),
        ("activeAssetCtx", WsEvent::ActiveAssetCtx(null.clone())),
        ("activeAssetData", WsEvent::ActiveAssetData(null.clone())),
        ("fastAssetCtxs", WsEvent::FastAssetCtxs(null.clone())),
        ("pac", WsEvent::Pac(null.clone())),
        ("sac", WsEvent::Sac(null.clone())),
        ("allDexsAssetCtxs", WsEvent::AllDexsAssetCtxs(null.clone())),
        (
            "outcomeMetaUpdates",
            WsEvent::OutcomeMetaUpdates(null.clone()),
        ),
        ("webData2", WsEvent::WebData2(null.clone())),
        ("webData3", WsEvent::WebData3(null.clone())),
        (
            "clearinghouseState",
            WsEvent::ClearinghouseState(null.clone()),
        ),
        ("spotState", WsEvent::SpotState(null.clone())),
        (
            "allDexsClearinghouseState",
            WsEvent::AllDexsClearinghouseState(null.clone()),
        ),
        ("openOrders", WsEvent::OpenOrders(null.clone())),
        ("orderUpdates", WsEvent::OrderUpdates(null.clone())),
        ("userEvents", WsEvent::User(null.clone())),
        ("user", WsEvent::User(null.clone())),
        ("userFills", WsEvent::UserFills(null.clone())),
        ("userFundings", WsEvent::UserFundings(null.clone())),
        (
            "userNonFundingLedgerUpdates",
            WsEvent::UserNonFundingLedgerUpdates(null.clone()),
        ),
        ("notification", WsEvent::Notification(null.clone())),
        ("twapStates", WsEvent::TwapStates(null.clone())),
        (
            "userTwapSliceFills",
            WsEvent::UserTwapSliceFills(null.clone()),
        ),
        ("userTwapHistory", WsEvent::UserTwapHistory(null.clone())),
    ];
    for (channel, expected) in cases {
        let data = match channel {
            "allMids" => serde_json::json!({"mids":{}}),
            "l2Book" => serde_json::json!({"coin":"BTC","time":0,"levels":[[],[]]}),
            "trades" | "candle" => serde_json::json!([]),
            "bbo" => serde_json::json!({"coin":"BTC","time":0,"bbo":[null,null]}),
            _ => null.clone(),
        };
        let actual = WsEvent::from_wire(serde_json::json!({
            "channel":channel,
            "data":data
        }))
        .unwrap();
        assert_eq!(
            std::mem::discriminant(&actual),
            std::mem::discriminant(&expected),
            "{channel}"
        );
        assert_eq!(actual.channel(), expected.channel(), "{channel}");
    }
    for (data, expected) in [
        (
            serde_json::json!({"s":{"coin":"BTC","time":0,"levels":[[],[]]}}),
            WsEvent::L2Snapshot(empty_book),
        ),
        (
            serde_json::json!({"u":{"c":"BTC","t":0,"l":[[],[]],"r":[[],[]]}}),
            WsEvent::L2Increment(veldra_exchange_protocol::WsBookDelta {
                coin: "".into(),
                time: 0,
                levels: [Vec::new(), Vec::new()],
                removed: [Vec::new(), Vec::new()],
            }),
        ),
        (
            serde_json::json!({"c":"encoded"}),
            WsEvent::L2CompressedIncrement(null.clone()),
        ),
    ] {
        let actual = WsEvent::from_wire(serde_json::json!({"channel":"l2","data":data})).unwrap();
        assert_eq!(
            std::mem::discriminant(&actual),
            std::mem::discriminant(&expected),
            "l2"
        );
        assert_eq!(actual.channel(), "l2");
    }
    for (channel, expected) in [
        ("userEvents", WsEvent::User(null.clone())),
        ("activeSpotAssetCtx", WsEvent::ActiveAssetCtx(null)),
    ] {
        let actual =
            WsEvent::from_wire(serde_json::json!({"channel":channel,"data":null})).unwrap();
        assert_eq!(
            std::mem::discriminant(&actual),
            std::mem::discriminant(&expected),
            "{channel}"
        );
        assert_eq!(actual.channel(), expected.channel(), "{channel}");
    }
}
