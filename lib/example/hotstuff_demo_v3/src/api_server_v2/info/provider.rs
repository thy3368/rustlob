use example_veldra_api_gateway::application::{InfoProvider, Output};
use serde_json::{Value, json};

use super::{account, market, order};
use crate::api_server_v2::committed_state::CommittedStateReader;

pub struct HotStuffInfoProvider {
    pub reader: CommittedStateReader,
    pub buyer: String,
}
impl InfoProvider for HotStuffInfoProvider {
    fn query(&self, q: &Value) -> Output {
        let snapshot = self.reader.latest()?;
        let state = &snapshot.state;
        let kind = q["type"].as_str().ok_or("Missing query type")?;
        let owner = q["user"]
            .as_str()
            .is_some_and(|s| self.buyer.eq_ignore_ascii_case(s));
        if q["dex"].as_str().is_some_and(|d| !d.is_empty()) {
            return Err("Unknown dex");
        }
        match kind {
            "meta" => Ok(json!({"universe":[]})),
            "spotClearinghouseState" => account::balances(state, owner),
            "userFees" => Ok(account::fees(state)),
            "userFills" | "userFillsByTime" => account::fills(state, q, owner),
            "openOrders" | "frontendOpenOrders" | "historicalOrders" | "orderStatus" => {
                order::query(state, kind, q, owner)
            }
            _ => market::query(state, kind, q),
        }
    }
}
