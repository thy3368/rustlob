use std::collections::BTreeMap;

use example_veldra_api_gateway::application::Output;
use lob_repo_v2::lob::AssetLobV2;
use serde_json::{Value, json};

use super::{Decimal, OrderSide, State, TradeBase, number, side, trades};

fn meta() -> Value {
    json!({"universe":[{"name":"@0","index":0,"tokens":[0,2],"isCanonical":true}],"tokens":[{"name":"BTC","index":0,"szDecimals":8,"weiDecimals":8},{"name":"USDT","index":2,"szDecimals":6,"weiDecimals":6}]})
}
fn book(state: &State, q: &Value) -> Output {
    if !q["nSigFigs"].is_null() || !q["mantissa"].is_null() {
        return Err("Grouped depth unavailable");
    }
    let lob = state
        .spot_symbol_lob
        .values()
        .next()
        .ok_or("Missing market")?;
    let mut bids = BTreeMap::new();
    let mut asks = BTreeMap::new();
    let mut time = 0;
    for o in state.user_symbol_orders.values().flatten() {
        time = time.max(o.order_base().updated_at);
        let Some(live) = lob.order(o.order_base().order_id) else {
            continue;
        };
        let b = live.order_base();
        let levels = if b.side == OrderSide::Buy {
            &mut bids
        } else {
            &mut asks
        };
        let (sz, n) = levels.entry(b.limit_px).or_insert((Decimal::ZERO, 0u64));
        *sz = sz.checked_add(b.size).ok_or("Depth overflow")?;
        *n = n.saturating_add(1);
    }
    let level = |(px, (sz, n))| json!({"px":number(px),"sz":number(sz),"n":n});
    let bids = bids
        .into_iter()
        .rev()
        .take(20)
        .map(level)
        .collect::<Vec<_>>();
    let asks = asks.into_iter().take(20).map(level).collect::<Vec<_>>();
    Ok(json!({"coin":"@0","time":time,"levels":[bids,asks]}))
}
fn candles(rows: &[&TradeBase], q: &Value) -> Output {
    let interval = q["interval"].as_str().ok_or("Missing interval")?;
    let minutes: u64 = match interval {
        "1m" => 1,
        "3m" => 3,
        "5m" => 5,
        "15m" => 15,
        "30m" => 30,
        "1h" => 60,
        "2h" => 120,
        "4h" => 240,
        "8h" => 480,
        "12h" => 720,
        "1d" => 1440,
        "3d" => 4320,
        "1w" => 10080,
        "1M" => 43200,
        _ => return Err("Invalid interval"),
    };
    let width = minutes.saturating_mul(60000);
    let start = q["startTime"].as_u64().unwrap_or(0);
    let end = q["endTime"].as_u64().unwrap_or(u64::MAX);
    let mut buckets = BTreeMap::new();
    for t in rows
        .iter()
        .filter(|t| (start..=end).contains(&t.created_at))
    {
        let px = t.price;
        let (_, h, l, c, v, n) = buckets
            .entry(
                t.created_at
                    .checked_div(width)
                    .ok_or("Invalid interval")?
                    .saturating_mul(width),
            )
            .or_insert((px, px, px, px, Decimal::ZERO, 0u64));
        *h = px.max(*h);
        *l = px.min(*l);
        *c = px;
        *v = v.checked_add(t.size).ok_or("Volume overflow")?;
        *n = n.saturating_add(1);
    }
    Ok(Value::Array(buckets.into_iter().map(|(time,(o,h,l,c,v,n))|json!({"t":time,"T":time.saturating_add(width.saturating_sub(1)),"s":"@0","i":interval,"o":number(o),"h":number(h),"l":number(l),"c":number(c),"v":number(v),"n":n})).collect()))
}
pub fn query(state: &State, kind: &str, q: &Value) -> Output {
    let req = if kind == "candleSnapshot" {
        &q["req"]
    } else {
        q
    };
    if req["coin"]
        .as_str()
        .is_some_and(|s| !matches!(s, "@0" | "BTC/USDT"))
    {
        return Err("Unknown market");
    }
    let lob = state
        .spot_symbol_lob
        .values()
        .next()
        .ok_or("Missing market")?;
    match kind {
        "spotMeta" => return Ok(meta()),
        "l2Book" => return book(state, q),
        _ => {}
    }
    if kind == "recentTrades" {
        return Ok(trade_rows(state, 0, 1000));
    }
    let rows = trades(state);
    let last = rows.last().map(|t| t.price);
    let mid = match (lob.best_bid(), lob.best_ask()) {
        (Some(b), Some(a)) => a
            .checked_add(b)
            .and_then(|sum| sum.checked_div(Decimal::TWO)),
        _ => last,
    };
    match kind {
        "allMids" => Ok(mid.map_or_else(|| json!({}), |m| json!({"@0":number(m)}))),
        "spotMetaAndAssetCtxs" => {
            let ctx =
                json!({"coin":"@0","midPx":mid.map(number),"markPx":last.or(mid).map(number)});
            Ok(json!([meta(), [ctx]]))
        }
        "candleSnapshot" => candles(&rows, req),
        _ => Err("Unsupported committed query"),
    }
}
pub fn trade_rows(state: &State, from: u64, limit: usize) -> Value {
    let rows = trades(state)
        .into_iter()
        .rev()
        .take_while(|t| t.trade_id >= from)
        .take(limit)
        .map(|t| {
            json!({"coin":"@0","tid":t.trade_id,"side":side(t.taker_side),
        "px":number(t.price),"sz":number(t.size),"time":t.created_at})
        })
        .collect();
    Value::Array(rows)
}
