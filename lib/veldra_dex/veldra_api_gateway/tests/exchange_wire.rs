#![expect(
    clippy::disallowed_methods,
    reason = "兼容性测试使用断言和 JSON fixture"
)]

use example_veldra_api_gateway::application::exchange::result::{
    OrderId, OrderResponse, OrderStatus, RestingOrder,
};
use example_veldra_api_gateway::endpoint::exchange_v5::response::ExchangeSuccess;
use example_veldra_api_gateway::endpoint::exchange_v5::wire::ExchangeAction;
use example_veldra_api_gateway::endpoint::exchange_v5::{ExchangeRequest, ExchangeResponse};
use serde_json::json;

#[test]
fn representative_action_shapes_are_typed() {
    let cases = [
        json!({"type":"order","grouping":"na","orders":[{"a":0,"b":true,"p":"1","s":"1","r":false,"t":{"limit":{"tif":"Gtc"}}}]}),
        json!({"type":"cancel","cancels":[{"a":0,"o":1}]}),
        json!({"type":"trailingStop","asset":0,"isBuy":true,"sz":"1","reduceOnly":false,"retracement":{"pct":"1%"},"activationPx":null}),
        json!({"type":"userOutcome","splitOutcome":{"outcome":1,"amount":"1"}}),
        json!({"type":"spotDeploy","enableFreezePrivilege":{"token":1}}),
        json!({"type":"perpDeploy","setOracle":{"dex":"xyz","oraclePxs":[],"markPxs":[],"externalPerpPxs":[]}}),
    ];
    for action in cases {
        let kind = action["type"].as_str().unwrap_or_default().to_owned();
        let parsed = serde_json::from_value::<ExchangeAction>(action);
        assert!(parsed.is_ok(), "{kind}: {parsed:?}");
    }
}

#[test]
fn request_types_preserve_decimal_text_and_signature_format() {
    let raw = json!({
        "action":{"type":"order","grouping":"na","orders":[{"a":0,"b":true,"p":"01.2300","s":"1","r":false,"t":{"limit":{"tif":"Gtc"}}}]},
        "nonce":7,"signature":{"r":"0x01","s":"0x02","v":27}
    });
    let raw_text = serde_json::to_string(&raw).unwrap();
    let request = serde_json::from_str::<ExchangeRequest>(&raw_text).unwrap();
    assert_eq!(request.nonce.0, 7);
    assert_eq!(request.action.get(), raw["action"].to_string());
    assert!(matches!(
        request.parse_action(),
        Ok(ExchangeAction::Order(_))
    ));
    assert_eq!(request.signature.v.parity(), 0);
}

#[test]
fn typed_response_matches_hyperliquid_status_shape() {
    let response = ExchangeResponse::Ok(ExchangeSuccess::Order(OrderResponse {
        statuses: vec![OrderStatus::Resting(RestingOrder {
            oid: OrderId(9),
            cloid: None,
            total_sz: None,
            avg_px: None,
        })],
    }));
    assert_eq!(
        serde_json::to_value(response).unwrap(),
        json!({
            "status":"ok","response":{"type":"order","data":{"statuses":[{"resting":{"oid":9}}]}}
        })
    );
}

#[test]
fn unknown_action_tags_are_rejected() {
    assert!(serde_json::from_value::<ExchangeAction>(json!({"type":"unknown"})).is_err());
}
