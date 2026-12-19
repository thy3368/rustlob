use example_veldra_api_gateway::application::{
    ExchangeError, FilledOrder, OrderId, OrderStatus, Price, RestingOrder, Size,
};
use hotstuff_demo_v3::CommandResult;
use rust_decimal::Decimal;
pub(crate) fn status(result: CommandResult) -> Result<OrderStatus, ExchangeError> {
    let value = match result {
        CommandResult::Cancel(Ok(_)) => return Err("Cancel status mapped separately"),
        CommandResult::Cancel(Err(e)) | CommandResult::Place(Err(e)) => {
            return Ok(OrderStatus::Error(e.to_string()));
        }
        CommandResult::Place(Ok(v)) => v,
    };
    let (kind, changes) = value
        .as_object()
        .and_then(|o| o.iter().next())
        .ok_or("Invalid place receipt")?;
    let order = &changes["created_order"]["order"]["after"]["order_base"];
    let oid = OrderId(order["order_id"].as_u64().ok_or("Missing committed oid")?);
    let cloid = order["cloid"]
        .as_str()
        .map(|s| s.parse())
        .transpose()
        .map_err(|_| "Invalid cloid")?;
    match kind.as_str() {
        "Resting" => Ok(OrderStatus::Resting(RestingOrder {
            oid,
            cloid,
            total_sz: None,
            avg_px: None,
        })),
        "Rejected" => Ok(OrderStatus::Error(
            "Order rejected by matching engine".into(),
        )),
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
                value = value
                    .checked_add(
                        qty.checked_mul(read("price")?)
                            .ok_or("Settlement overflow")?,
                    )
                    .ok_or("Settlement overflow")?;
            }
            let avg = value.checked_div(size).ok_or("Empty settlement")?;
            let total_sz = Size(size.normalize().to_string());
            let avg_px = Price(avg.normalize().to_string());
            if kind == "PartiallyFilled" {
                Ok(OrderStatus::Resting(RestingOrder {
                    oid,
                    cloid,
                    total_sz: Some(total_sz),
                    avg_px: Some(avg_px),
                }))
            } else {
                Ok(OrderStatus::Filled(FilledOrder {
                    oid,
                    cloid,
                    total_sz,
                    avg_px,
                }))
            }
        }
        _ => Err("Unknown place receipt"),
    }
}
