use example_core_use_case::entity::account::coin::Coin;
use example_core_use_case::entity::account::symbol::Symbol;
use example_core_use_case::entity::common::identifiers::OrderId;
use example_core_use_case::{
    CancelSpotOrderFsmV3Cmd, OrderGroupRelation, OrderSide, OrderTif, OrderType,
    PlaceSpotOrderPipelineV2Cmd,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use use_case_executor::trading::spot::v3::build_spot_block_executor_v3::{
    CancelSpotBlockExecutionResult, PlaceSpotBlockExecutionResult, SpotBlockCommandV2,
};

pub const DEFAULT_ADDR: &str = "127.0.0.1:39005";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Command {
    pub request_id: String,
    pub command: SpotBlockCommandV2,
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct CommittedReceipt<R = CommandResult> {
    pub request_id: String,
    pub height: u64,
    pub result: R,
}

#[derive(Debug, Serialize)]
pub enum CommandResultRef<'r, 'a> {
    Place(&'r PlaceSpotBlockExecutionResult<'a>),
    Cancel(&'r CancelSpotBlockExecutionResult<'a>),
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub enum CommandResult {
    Place(Result<serde_json::Value, serde_json::Value>),
    Cancel(Result<serde_json::Value, serde_json::Value>),
}

impl CommandResult {
    pub fn is_ok(&self) -> bool {
        match self {
            Self::Place(result) | Self::Cancel(result) => result.is_ok(),
        }
    }
}

/// 下单和撤单共享同一个 Cloid，各自使用独立的请求 ID。
pub fn examples(order_id: u64) -> Result<[Command; 2], Box<dyn std::error::Error>> {
    let cloid = common_entity::Cloid::from_bytes(u128::from(order_id).to_be_bytes());
    let place_command = PlaceSpotOrderPipelineV2Cmd {
        party_id: example_core_use_case::PartyId::new("buyer").map_err(|_| "invalid party")?,
        order_id,
        symbol: Symbol::new(1, Coin::BTC, Coin::USDT),
        side: OrderSide::Buy,
        price: Decimal::from(100),
        size: Decimal::from(2),
        order_type: OrderType::Limit { tif: OrderTif::Gtc },
        relation: OrderGroupRelation::Standalone,
        cloid: Some(cloid),
        fee_bps: 10,
    };
    let cancel_command = CancelSpotOrderFsmV3Cmd {
        order_id: OrderId::Cloid(cloid),
    };
    Ok([
        Command {
            request_id: format!("place-{order_id}"),
            command: SpotBlockCommandV2::Place(place_command),
        },
        Command {
            request_id: format!("cancel-{order_id}"),
            command: SpotBlockCommandV2::Cancel(cancel_command),
        },
    ])
}
