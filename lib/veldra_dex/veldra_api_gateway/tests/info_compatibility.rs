#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "测试断言"
)]
use example_veldra_api_gateway::*;
use serde_json::{Value, json};
fn service() -> InfoV3 {
    InfoV3::new(OfflineBackend::load(&Config::default()).unwrap().info())
}
#[test]
fn query_catalog() {
    let info = service();
    let rows: Vec<Value> =
        serde_json::from_str(include_str!("../fixtures/info/queries.json")).unwrap();
    assert_eq!(rows.len(), 63);
    for q in rows {
        assert!(info.handle(&q).is_ok(), "{q}")
    }
    for q in [
        json!({"type":"missing"}),
        json!({"type":"openOrders","user":"bad"}),
        json!({"type":"l2Book","coin":"BTC","nSigFigs":3,"mantissa":2}),
        json!({"type":"meta","dex":"unknown"}),
    ] {
        assert!(info.handle(&q).is_err())
    }
}
#[test]
fn aggregation_time_and_dex() {
    let info = service();
    let query = |v: Value| info.handle(&v).unwrap();
    let book = query(json!({"type":"l2Book","coin":"BTC","nSigFigs":4}));
    assert_eq!(book["levels"][0][0], json!({"px":"64990","sz":"10","n":10}));
    assert_eq!(book["levels"][1][0]["px"], "65010");
    assert_eq!(
        query(json!({"type":"allMids","dex":"xyz"})),
        json!({"xyz:XYZ":"100"})
    );
    let end = 1767225600000u64;
    for (start, count) in [(0, 5000), (end - 60000, 2), (end, 1), (end + 1, 0)] {
        let rows = query(
            json!({"type":"candleSnapshot","req":{"coin":"BTC","interval":"1m","startTime":start,"endTime":end}}),
        );
        assert_eq!(rows.as_array().unwrap().len(), count)
    }
}
#[test]
fn interval_boundaries() {
    let info = service();
    for (name, minutes) in [
        ("1m", 1u64),
        ("3m", 3),
        ("5m", 5),
        ("15m", 15),
        ("30m", 30),
        ("1h", 60),
        ("2h", 120),
        ("4h", 240),
        ("8h", 480),
        ("12h", 720),
        ("1d", 1440),
        ("3d", 4320),
        ("1w", 10080),
        ("1M", 43200),
    ] {
        let t = 1767225600000u64;
        let result=info.handle(&json!({"type":"candleSnapshot","req":{"coin":"ETH","interval":name,"startTime":t,"endTime":t}})).unwrap();
        assert_eq!(
            result[0]["T"].as_u64().unwrap() + 1 - result[0]["t"].as_u64().unwrap(),
            minutes * 60000
        );
    }
}
