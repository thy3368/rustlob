use serde::Deserialize;
use serde_json::value::RawValue;

use crate::*;
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExchangeRequest {
    pub action: Box<RawValue>,
    pub nonce: Nonce,
    pub signature: Signature,
    pub vault_address: Option<Address>,
    pub expires_after: Option<TimestampMs>,
}

impl ExchangeRequest {
    pub fn parse_action(&self) -> Result<ExchangeAction, &'static str> {
        serde_json::from_str(self.action.get())
            .map_err(|_| "Failed to deserialize the JSON body into the target type")
    }
}
