mod receipt;

use example_core_use_case::entity::account::coin::Coin;
use example_core_use_case::entity::account::symbol::Symbol;
use example_core_use_case::entity::common::identifiers::OrderId;
use example_core_use_case::{
    CancelSpotOrderFsmV3Cmd, OrderGroupRelation, OrderSide, OrderTif, OrderType,
    PlaceSpotOrderPipelineV2Cmd,
};
pub use receipt::{CommittedExecution, SubmitError};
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
pub struct CommittedReceipt<R> {
    pub request_id: String,
    pub height: u64,
    pub result: R,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub enum CommandResult<'a> {
    Place(PlaceSpotBlockExecutionResult<'a>),
    Cancel(CancelSpotBlockExecutionResult<'a>),
}

impl CommandResult<'_> {
    pub fn is_ok(&self) -> bool {
        matches!(self, Self::Place(Ok(_)) | Self::Cancel(Ok(_)))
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
    let suffix = order_id.to_string();
    Ok([
        Command {
            request_id: ["place-", &suffix].concat(),
            command: SpotBlockCommandV2::Place(place_command),
        },
        Command {
            request_id: ["cancel-", &suffix].concat(),
            command: SpotBlockCommandV2::Cancel(cancel_command),
        },
    ])
}
