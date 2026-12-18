use example_core_use_case::{
    CancelSpotOrderFsmV3Cmd, OrderGroupRelation, OrderId, OrderSide, OrderTif, OrderType, PartyId,
    PlaceSpotOrderPipelineV2Cmd,
};
use example_outbound_adapter::database::State4BuildBlock;
use example_veldra_api_gateway::application::VerifiedAction;
use rust_decimal::Decimal;
use serde_json::Value;
use use_case_executor::trading::spot::v3::build_spot_block_executor_v3::SpotBlockCommandV2;

use crate::Command;

fn amount(v: &Value) -> Result<Decimal, &'static str> {
    Decimal::from_str_exact(v.as_str().ok_or("Expected decimal string")?)
        .ok()
        .filter(|d| *d > Decimal::ZERO)
        .ok_or("Invalid price or size")
}
pub(super) fn map(
    r: &VerifiedAction<'_>,
    index: usize,
    v: &Value,
    state: &State4BuildBlock,
) -> Result<Command, &'static str> {
    let kind = &r.action["type"];
    let asset = if kind == "cancelByCloid" {
        &v["asset"]
    } else {
        &v["a"]
    };
    if asset != 10000 {
        return Err("Unsupported asset");
    }
    let command = if kind == "order" {
        if v["r"] != false || !v["t"]["trigger"].is_null() {
            return Err("Only standalone spot limits supported");
        }
        let tif = match v["t"]["limit"]["tif"].as_str() {
            Some("Alo") => OrderTif::Alo,
            Some("Ioc") => OrderTif::Ioc,
            Some("Gtc") => OrderTif::Gtc,
            _ => return Err("Unsupported order type"),
        };
        let price = amount(&v["p"])?;
        let size = amount(&v["s"])?;
        price
            .checked_mul(size)
            .filter(|x| *x > Decimal::ZERO && *x <= Decimal::from(u64::MAX))
            .ok_or("Invalid notional")?;
        let cloid = v["c"]
            .as_str()
            .map(common_entity::Cloid::parse)
            .transpose()
            .map_err(|_| "Invalid cloid")?;
        SpotBlockCommandV2::Place(PlaceSpotOrderPipelineV2Cmd {
            party_id: PartyId::new("buyer").map_err(|_| "Invalid party")?,
            order_id: r
                .nonce
                .checked_mul(1000)
                .and_then(|n| n.checked_add(index as u64))
                .ok_or("Order ID overflow")?,
            symbol: *state
                .spot_symbol_lob
                .keys()
                .next()
                .ok_or("Unknown market")?,
            side: if v["b"] == true {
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
        })
    } else {
        let order_id = if kind == "cancel" {
            OrderId::Oid(v["o"].as_u64().ok_or("Invalid oid")?)
        } else {
            OrderId::cloid(v["cloid"].as_str().ok_or("Missing cloid")?)
                .map_err(|_| "Invalid cloid")?
        };
        SpotBlockCommandV2::Cancel(CancelSpotOrderFsmV3Cmd { order_id })
    };
    Ok(Command {
        request_id: [r.signer.as_str(), &r.nonce.to_string(), &index.to_string()].join("-"),
        command,
    })
}
