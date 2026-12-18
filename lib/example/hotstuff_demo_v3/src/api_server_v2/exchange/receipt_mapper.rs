use example_veldra_api_gateway::application::Output;
use hotstuff_demo_v3::CommandResult;
use rust_decimal::Decimal;
use serde_json::json;

pub(crate) fn status(result: CommandResult) -> Output {
    let value = match result {
        CommandResult::Cancel(Ok(_)) => return Ok(json!("success")),
        CommandResult::Cancel(Err(e)) | CommandResult::Place(Err(e)) => {
            return Ok(json!({"error":e.to_string()}));
        }
        CommandResult::Place(Ok(v)) => v,
    };
    let (kind, changes) = value
        .as_object()
        .and_then(|o| o.iter().next())
        .ok_or("Invalid place receipt")?;
    let order = &changes["created_order"]["order"]["after"]["order_base"];
    let oid = order["order_id"].as_u64().ok_or("Missing committed oid")?;
    let mut data = json!({"oid":oid});
    if !order["cloid"].is_null() {
        data["cloid"] = order["cloid"].clone()
    }
    match kind.as_str() {
        "Resting" => Ok(json!({"resting":data})),
        "Rejected" => Err("Order rejected by matching engine"),
        "Filled" | "PartiallyFilled" | "CanceledAfterPartialFill" => {
            let mut size = Decimal::ZERO;
            let mut value = Decimal::ZERO;
            for entry in changes["settled"]["settled_trades"]
                .as_array()
                .ok_or("Missing settlements")?
            {
                let trade = &entry["after"]["comon_trade"];
                let read = |k: &str| {
                    trade[k]
                        .as_str()
                        .and_then(|s| Decimal::from_str_exact(s).ok())
                        .ok_or("Invalid settlement")
                };
                let qty = read("size")?;
                size = size.checked_add(qty).ok_or("Settlement size overflow")?;
                value = qty
                    .checked_mul(read("price")?)
                    .and_then(|cost| value.checked_add(cost))
                    .ok_or("Settlement value overflow")?;
            }
            data["totalSz"] = json!(size.normalize().to_string());
            data["avgPx"] = json!(
                value
                    .checked_div(size)
                    .ok_or("Empty settlement")?
                    .normalize()
                    .to_string()
            );
            if kind == "PartiallyFilled" {
                Ok(json!({"resting":data}))
            } else {
                Ok(json!({"filled":data}))
            }
        }
        _ => Err("Unknown place receipt"),
    }
}
