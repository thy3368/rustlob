use example_veldra_api_gateway::application::Output;
use serde_json::{Value, json};

use super::{Decimal, State, number, side, trades};

pub fn balances(state: &State, owner: bool) -> Output {
    let mut rows = Vec::new();
    for (coin, map) in [
        ("BTC", &state.user_symbol_base_balance),
        ("USDT", &state.user_symbol_quote_balance),
    ] {
        for ((p, _), b) in map {
            if owner && p.as_ref() == "buyer" {
                rows.push(json!({"coin":coin,"token":b.coin_idx(),"total":number(b.total().ok_or("Balance overflow")?),"hold":number(b.frozen())}));
            }
        }
    }
    Ok(json!({"balances":rows}))
}
pub fn fees(state: &State) -> Value {
    let maker = number(Decimal::from_i128_with_scale(
        i128::from(state.maker_fee_bps),
        4,
    ));
    let taker = number(Decimal::from_i128_with_scale(
        i128::from(state.taker_fee_bps),
        4,
    ));
    json!({"userSpotAddRate":maker,"userSpotCrossRate":taker,"feeSchedule":{"spotAdd":maker,"spotCross":taker}})
}
pub fn fills(state: &State, q: &Value, owner: bool) -> Output {
    if q["aggregateByTime"] == true {
        return Err("Aggregated fills unavailable");
    }
    let start = q["startTime"].as_u64().unwrap_or(0);
    let end = q["endTime"].as_u64().unwrap_or(u64::MAX);
    let mut rows = Vec::new();
    for t in trades(state).into_iter().rev() {
        let taker = t.taker_party.as_ref() == "buyer";
        if !owner
            || (!taker && t.maker_party.as_ref() != "buyer")
            || !(start..=end).contains(&t.created_at)
        {
            continue;
        }
        let dir = if taker {
            side(t.taker_side)
        } else if side(t.taker_side) == "B" {
            "A"
        } else {
            "B"
        };
        let oid = if taker {
            t.taker_order_id
        } else {
            t.maker_order_id
        };
        let fee = if taker { t.taker_fee } else { t.maker_fee };
        rows.push(json!({"coin":"@0","tid":t.trade_id,"oid":oid,"time":t.created_at,"side":dir,"dir":if dir=="B"{"Buy"}else{"Sell"},"px":number(t.price),"sz":number(t.size),"crossed":taker,"fee":number(fee),"feeToken":"USDT"}));
    }
    Ok(Value::Array(rows))
}
