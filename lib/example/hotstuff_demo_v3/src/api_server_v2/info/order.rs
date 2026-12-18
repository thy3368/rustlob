use common_entity::Function;
use example_core_use_case::{
    OpenSpotOrdersQuery, OpenSpotOrdersQueryUseCase, SpotOrderStatus, SpotOrderV7,
    SpotOrderV7ReadModel,
};
use example_veldra_api_gateway::application::Output;
use serde_json::{Value, json};

use super::{State, number, side};

fn row(o: &SpotOrderV7, detail: bool) -> Value {
    let b = o.order_base();
    let mut row = json!({"coin":"@0","side":side(b.side),"limitPx":number(b.limit_px),"sz":number(b.size),"origSz":number(b.orig_size),"oid":b.order_id,"timestamp":b.created_at,"cloid":b.cloid});
    if detail {
        row["orderType"] = json!("Limit");
        row["tif"] = json!(b.tif);
        row["reduceOnly"] = json!(b.reduce_only);
        row["isTrigger"] = json!(false);
        row["isPositionTpsl"] = json!(false);
        row["triggerCondition"] = json!("N/A");
        row["triggerPx"] = json!("0");
        row["children"] = json!([]);
    }
    row
}
fn history(o: &SpotOrderV7) -> Value {
    let status = match o.status() {
        SpotOrderStatus::PartiallyFilled => "open",
        s => s.as_str(),
    };
    json!({"order":row(o,true),"status":status,"statusTimestamp":o.order_base().updated_at})
}
pub fn query(state: &State, kind: &str, q: &Value, owner: bool) -> Output {
    let orders = state
        .user_symbol_orders
        .iter()
        .filter(|((p, _), _)| owner && p.as_ref() == "buyer")
        .flat_map(|(_, v)| v);
    match kind {
        "openOrders" | "frontendOpenOrders" => {
            // 网关完成地址校验，领域模型中的 owner 使用创世账户名。
            let open = OpenSpotOrdersQueryUseCase
                .compute_query(
                    &OpenSpotOrdersQuery {
                        user: "buyer".into(),
                        dex: None,
                    },
                    SpotOrderV7ReadModel(orders.cloned().collect()),
                )
                .map_err(|_| "Order query failed")?;
            Ok(Value::Array(
                open.iter()
                    .map(|o| row(o, kind == "frontendOpenOrders"))
                    .collect(),
            ))
        }
        "orderStatus" => {
            let id = &q["oid"];
            let found = orders.into_iter().find(|o| {
                let b = o.order_base();
                id.as_u64() == Some(b.order_id)
                    || b.cloid.is_some_and(|c| {
                        id.as_str()
                            .is_some_and(|s| c.to_string().eq_ignore_ascii_case(s))
                    })
            });
            Ok(found.map_or_else(
                || json!({"status":"unknownOid"}),
                |o| json!({"status":"order","order":history(o)}),
            ))
        }
        _ => {
            let mut rows = orders.collect::<Vec<_>>();
            rows.sort_by_key(|o| std::cmp::Reverse(o.order_base().updated_at));
            Ok(Value::Array(rows.into_iter().map(history).collect()))
        }
    }
}
