use serde_json::Value;

use super::Output;
use crate::Network;
pub struct VerifiedAction<'a> {
    pub signer: String,
    pub vault: Option<String>,
    pub nonce: u64,
    pub action: &'a Value,
    pub cosigners: Vec<String>,
}
pub trait ExchangeExecutor: Send + Sync {
    fn network(&self) -> Network;
    fn execute(&self, action: VerifiedAction<'_>) -> Output;
}
