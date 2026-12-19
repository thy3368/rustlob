use example_core_use_case::{
    CancelSpotOrderFsmV3Cmd, OrderGroupRelation, OrderId, OrderSide, OrderTif, OrderType, PartyId,
    PlaceSpotOrderPipelineV2Cmd,
};
use example_outbound_adapter::database::State4BuildBlock;
use example_veldra_api_gateway::application::{ExchangeCommand, VerifiedAction};
use rust_decimal::Decimal;
use use_case_executor::trading::spot::v3::build_spot_block_executor_v3::SpotBlockCommandV2;

use crate::Command;
fn amount(s: &str) -> Result<Decimal, &'static str> {
    Decimal::from_str_exact(s)
        .ok()
        .filter(|d| *d > Decimal::ZERO)
        .ok_or("Invalid price or size")
}
pub(super) fn map(
    r: &VerifiedAction,
    index: usize,
    state: &State4BuildBlock,
) -> Result<Command, &'static str> {
    let ExchangeCommand::Order(action) = &r.action else {
        return Err("Only order command supported");
    };
    if action.grouping != example_veldra_api_gateway::application::exchange::OrderGrouping::Na {
        return Err("Unsupported grouping");
    }
    let v = action.orders.get(index).ok_or("Invalid order index")?;
    if v.asset.0 != 10000 {
        return Err("Unsupported asset");
    }
    if v.reduce_only {
        return Err("Only standalone spot limits supported");
    }
    let tif = match &v.order_type {
        example_veldra_api_gateway::application::exchange::OrderType::Limit(l) => match l.tif {
            example_veldra_api_gateway::application::exchange::TimeInForce::Alo => OrderTif::Alo,
            example_veldra_api_gateway::application::exchange::TimeInForce::Ioc => OrderTif::Ioc,
            example_veldra_api_gateway::application::exchange::TimeInForce::Gtc => OrderTif::Gtc,
            _ => return Err("Unsupported order type"),
        },
        _ => return Err("Unsupported order type"),
    };
    let price = amount(&v.price.0)?;
    let size = amount(&v.size.0)?;
    price
        .checked_mul(size)
        .filter(|x| *x > Decimal::ZERO && *x <= Decimal::from(u64::MAX))
        .ok_or("Invalid notional")?;
    let cloid = v
        .cloid
        .map(|c| common_entity::Cloid::parse(&c.to_string()))
        .transpose()
        .map_err(|_| "Invalid cloid")?;
    let command = SpotBlockCommandV2::Place(PlaceSpotOrderPipelineV2Cmd {
        party_id: PartyId::new("buyer").map_err(|_| "Invalid party")?,
        order_id: r
            .nonce
            .0
            .checked_mul(1000)
            .and_then(|n| n.checked_add(index as u64))
            .ok_or("Order ID overflow")?,
        symbol: *state
            .spot_symbol_lob
            .keys()
            .next()
            .ok_or("Unknown market")?,
        side: if v.is_buy {
            OrderSide::Buy
        } else {
            OrderSide::Sell
        },
        price,
        size,
        order_type: OrderType::Limit { tif },
        relation: OrderGroupRelation::Standalone,
        cloid,
        fee_bps: state.taker_fee_bps,
    });
    Ok(Command {
        request_id: format!("{}-{}-{}", r.signer, r.nonce.0, index),
        command,
    })
}

pub(super) fn map_cancel(
    r: &VerifiedAction,
    index: usize,
    asset: u64,
    id: OrderId,
) -> Result<Command, &'static str> {
    if asset != 10000 {
        return Err("Unsupported asset");
    }
    Ok(Command {
        request_id: format!("{}-{}-{}", r.signer, r.nonce.0, index),
        command: SpotBlockCommandV2::Cancel(CancelSpotOrderFsmV3Cmd { order_id: id }),
    })
}
