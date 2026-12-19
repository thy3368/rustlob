#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "测试断言"
)]
use example_veldra_api_gateway::*;
use serde_json::Value;
#[test]
fn subscription_replay() {
    let backend = OfflineBackend::load(&Config::default()).unwrap();
    let source = backend.events();
    let rows: Vec<Value> =
        serde_json::from_str(include_str!("../fixtures/ws/subscriptions.json")).unwrap();
    assert_eq!(rows.len(), 28);
    for sub in rows {
        let snapshot = source.event(&sub, 0).unwrap();
        let next = source.event(&sub, 1).unwrap();
        match sub["type"].as_str().unwrap() {
            "l2" => {
                assert_eq!(snapshot["levels"][0][0]["px"], next["l"][0][0]["p"]);
                assert_ne!(snapshot["levels"][0][0]["sz"], next["l"][0][0]["s"])
            }
            "userFills"
            | "userFundings"
            | "userNonFundingLedgerUpdates"
            | "userTwapSliceFills"
            | "userTwapHistory" => {
                assert_eq!(snapshot["isSnapshot"], true);
                assert_eq!(next["isSnapshot"], false)
            }
            _ => assert!(!snapshot.is_null()),
        }
    }
}
