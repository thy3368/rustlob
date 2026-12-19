use rust_decimal::Decimal;
use serde_json::{Value, json};

use super::super::{FixtureProvider, InfoQueryService};

fn query(q: Value) -> Value {
    let res = InfoQueryService(FixtureProvider)
        .query(serde_json::from_value(q).unwrap())
        .unwrap();
    serde_json::from_slice(&res.0).unwrap()
}
#[test]
fn markets_follow_sdk_indices() {
    let dex = query(json!({"type":"perpDexs"}));
    let markets = query(json!({"type":"allPerpMetas"}));
    assert_eq!(
        dex.as_array().unwrap().len(),
        markets.as_array().unwrap().len()
    );
    for (i, d) in dex.as_array().unwrap().iter().enumerate() {
        let name = d["name"].as_str().unwrap_or("");
        let pair = query(json!({"type":"metaAndAssetCtxs","dex":name}));
        assert_eq!(pair[0], markets[i]);
        assert_eq!(
            pair[0]["universe"].as_array().unwrap().len(),
            pair[1].as_array().unwrap().len()
        );
    }
    let spot = query(json!({"type":"spotMetaAndAssetCtxs"}));
    assert_eq!(spot[0], query(json!({"type":"spotMeta"})));
    for pair in spot[0]["universe"].as_array().unwrap() {
        let i = pair["index"].as_u64().unwrap() as usize;
        assert_eq!(pair["name"], spot[1][i]["coin"]);
    }
    let mids = query(json!({"type":"allMids"}));
    assert_eq!(mids["@107"], spot[1][107]["midPx"]);
    assert!(mids["BTC"].is_string() && mids["@107"].is_string() && mids["xyz:XYZ100"].is_null());
    assert_eq!(
        query(
            json!({"type":"activeAssetData","user":"0x0000000000000000000000000000000000000001","coin":"BTC"})
        )["markPx"],
        query(json!({"type":"metaAndAssetCtxs"}))[1][0]["markPx"]
    );
}

#[test]
fn book_groups_outward_and_conserves_quantity() {
    let px = |v: &Value| v.as_str().unwrap().parse::<Decimal>().unwrap();
    for coin in ["BTC", "xyz:XYZ100", "@1", "PURR/USDC"] {
        let full = query(json!({"type":"l2Book","coin":coin}));
        for digits in 2..=5 {
            let grouped = query(json!({"type":"l2Book","coin":coin,"nSigFigs":digits}));
            assert_eq!(
                px(&grouped["spread"]),
                px(&full["levels"][1][0]["px"]) - px(&full["levels"][0][0]["px"])
            );
            for side in 0..2 {
                let original = full["levels"][side].as_array().unwrap();
                if coin != "PURR/USDC" {
                    assert_eq!(original.len(), 20);
                }
                let levels = grouped["levels"][side].as_array().unwrap();
                assert!(levels.len() <= 20);
                let sum = |rows: &[Value]| rows.iter().map(|r| px(&r["sz"])).sum::<Decimal>();
                assert_eq!(sum(original), sum(levels));
                let best = px(&levels[0]["px"]);
                let raw = px(&original[0]["px"]);
                assert!(if side == 0 { best <= raw } else { best >= raw });
            }
        }
    }
    let book = query(json!({"type":"l2Book","coin":"BTC","nSigFigs":3}));
    assert_eq!(book["levels"][0][0]["px"], "44200.0");
    assert_eq!(book["levels"][1][0]["px"], "44300.0");
}

#[test]
fn ranges_are_inclusive() {
    for (kind, t, field) in [
        ("fundingHistory", 1797465600052u64, "time"),
        ("userFillsByTime", 1791244800027, "time"),
    ] {
        let request = |a: u64, b: u64| {
            query(
                json!({"type":kind,"coin":"BTC","user":"0x0000000000000000000000000000000000000001","startTime":a,"endTime":b}),
            )
        };
        assert_eq!(request(t, t)[0][field], t);
        assert_eq!(request(t + 1, t + 1), json!([]));
        assert_eq!(request(t - 1, t - 1), json!([]));
    }
    for interval in [
        "1m", "3m", "5m", "15m", "30m", "1h", "2h", "4h", "8h", "12h", "1d", "3d", "1w", "1M",
    ] {
        let rows = query(
            json!({"type":"candleSnapshot","req":{"coin":"ETH","interval":interval,"startTime":0}}),
        );
        assert_eq!(rows[0]["i"], interval);
    }
    let candles = |start: u64, end: u64, interval: &str| {
        query(
            json!({"type":"candleSnapshot","req":{"coin":"BTC","interval":interval,"startTime":start,"endTime":end}}),
        )
    };
    let t = 1797465600000;
    assert_eq!(candles(t, t, "15m")[0]["o"], "44026.0");
    assert_eq!(candles(t, t, "1d")[0]["o"], "44026.0");
    assert_eq!(candles(t - 1, t - 1, "15m"), json!([]));
    assert_eq!(
        candles(t + 899999, t + 899999, "15m")
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(candles(u64::MAX, u64::MAX, "15m"), json!([]));
}
#[test]
fn account_isolation_and_fills() {
    for user in [
        "0000000000000000000000000000000000000000",
        "0000000000000000000000000000000000000001",
        "1111111111111111111111111111111111111111",
    ] {
        assert_eq!(
            query(json!({"type":"userRole","user":user}))["role"],
            "user"
        );
        assert!(
            !query(json!({"type":"spotClearinghouseState","user":user}))["balances"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }
    let sample = "0x0000000000000000000000000000000000000001";
    let absent = "0x1000000000000000000000000000000000000001";
    for user in [absent, "0x0000000000000000000000000000000000000002"] {
        assert_eq!(query(json!({"type":"userFills","user":user})), json!([]));
        assert_eq!(
            query(json!({"type":"clearinghouseState","user":user}))["withdrawable"],
            "0.0"
        );
    }
    assert_eq!(
        query(json!({"type":"clearinghouseState","user":sample}))["withdrawable"],
        "0.1"
    );
    let zero = "0000000000000000000000000000000000000000";
    assert_eq!(
        query(json!({"type":"userFills","user":zero,"aggregateByTime":true}))
            .as_array()
            .unwrap()
            .len(),
        4
    );
    assert!(
        !query(json!({"type":"referral","user":zero}))["tokenToState"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn grouped_levels_are_unique() {
    let grouped = query(json!({"type":"l2Book","coin":"BTC","nSigFigs":3}));
    for levels in grouped["levels"].as_array().unwrap() {
        assert_eq!(levels.as_array().unwrap().len(), 1);
    }
    let spot = query(json!({"type":"l2Book","coin":"PURR/USDC","nSigFigs":3}));
    assert_eq!(spot["levels"][0][0]["px"], "0.0557");
    assert_eq!(spot["levels"][1][0]["px"], "0.0558");
}
