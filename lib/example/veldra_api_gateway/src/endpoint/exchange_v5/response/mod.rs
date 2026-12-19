use serde::{Deserialize, Serialize};

pub use crate::application::exchange::result::*;
pub type ExchangeSuccess = ExchangeResult;
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", content = "response", rename_all = "lowercase")]
pub enum ExchangeResponse {
    Ok(ExchangeSuccess),
    Err(String),
}
