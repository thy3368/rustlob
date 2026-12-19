mod receipt;

pub use receipt::{CommittedExecution, SubmitError};
use serde::{Deserialize, Serialize};
use use_case_executor::trading::spot::v3::build_spot_block_executor_v3::{
    CancelSpotBlockExecutionResult, PlaceSpotBlockExecutionResult, SpotBlockCommandV2,
};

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

#[allow(
    clippy::large_enum_variant,
    reason = "回执结果借用同一 arena，保持现有零拷贝布局"
)]
#[derive(Debug, Serialize, PartialEq, Eq)]
pub enum CommandResult<'a> {
    Place(PlaceSpotBlockExecutionResult<'a>),
    Cancel(CancelSpotBlockExecutionResult<'a>),
}
