use example_core_use_case::CancelSpotOrderFsmV3Changes;
use example_core_use_case::pipe::line::place_spot_order_pipeline_v2::PlaceSpotOrderPipelineV2Changes as Place;
use example_veldra_api_gateway::application::{
    CancelStatus, Cloid, ExchangeError, FilledOrder, OrderId, OrderStatus, Price, RestingOrder,
    Size,
};
use rust_decimal::Decimal;

// 保持网关既有的结构化错误文本。
pub(crate) fn error_text(error: &impl serde::Serialize) -> Result<String, ExchangeError> {
    serde_json::to_string(error).map_err(|_| "Invalid execution error")
}

pub(crate) fn map_cancel(
    _changes: &CancelSpotOrderFsmV3Changes<'_>,
) -> Result<CancelStatus, ExchangeError> {
    Ok(CancelStatus::Success)
}

pub(crate) fn map_place(changes: &Place<'_>) -> Result<OrderStatus, ExchangeError> {
    let (created, settlement) = match changes {
        Place::Rejected { .. } => {
            return Ok(OrderStatus::Error(
                "Order rejected by matching engine".into(),
            ));
        }
        Place::Resting { created_order, .. } => (created_order, None),
        Place::Filled {
            created_order,
            settled,
            ..
        }
        | Place::PartiallyFilled {
            created_order,
            settled,
            ..
        }
        | Place::CanceledAfterPartialFill {
            created_order,
            settled,
            ..
        } => (created_order, Some(settled)),
    };
    let order = created.after().order_base();
    let oid = OrderId(order.order_id);
    let cloid = order.cloid.map(|id| Cloid(*id.as_bytes()));
    let Some(settled) = settlement else {
        return Ok(OrderStatus::Resting(RestingOrder {
            oid,
            cloid,
            total_sz: None,
            avg_px: None,
        }));
    };
    let mut size = Decimal::ZERO;
    let mut value = Decimal::ZERO;
    for entry in &settled.settled_trades {
        let trade = &entry.after().comon_trade;
        size = size
            .checked_add(trade.size)
            .ok_or("Settlement size overflow")?;
        let amount = trade
            .size
            .checked_mul(trade.price)
            .ok_or("Settlement overflow")?;
        value = value.checked_add(amount).ok_or("Settlement overflow")?;
    }
    let avg = value.checked_div(size).ok_or("Empty settlement")?;
    let total_sz = Size(size.normalize().to_string());
    let avg_px = Price(avg.normalize().to_string());
    if matches!(changes, Place::PartiallyFilled { .. }) {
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
