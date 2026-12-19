use serde_json::Value;
use veldra_exchange_protocol::WsSubscription;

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
