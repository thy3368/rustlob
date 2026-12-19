mod error;
mod http;
pub mod response;
pub mod signing;
mod validation;
pub mod wire;
use std::sync::Arc;

pub use response::ExchangeResponse;
use serde::Deserialize;
use serde_json::Value;
pub use wire::{ExchangeAction, ExchangeRequest};

use crate::application::{ExchangeExecutor, Output};
use crate::endpoint::INVALID;
#[derive(Clone)]
pub struct ExchangeV5(Arc<dyn ExchangeExecutor>);
impl ExchangeV5 {
    pub fn new(inner: Arc<dyn ExchangeExecutor>) -> Self {
        Self(inner)
    }
    pub fn handle(&self, v: &Value) -> Output {
        serde_json::to_value(self.handle_typed(v)?).map_err(|_| INVALID)
    }
    pub fn handle_typed(&self, v: &Value) -> Result<ExchangeResponse, &'static str> {
        if !v["signature"].is_object() {
            return Err(INVALID);
        }
        let request = match ExchangeRequest::deserialize(v) {
            Ok(r) => r,
            Err(_) => {
                ExchangeAction::deserialize(&v["action"])
                    .map_err(|_| INVALID)?
                    .validate()?;
                if v["nonce"].is_u64()
                    && (v["expiresAfter"].is_null() || v["expiresAfter"].is_u64())
                    && (v["vaultAddress"].is_null()
                        || v["vaultAddress"]
                            .as_str()
                            .is_some_and(crate::endpoint::address))
                    && wire::Signature::deserialize(&v["signature"]).is_err()
                {
                    return Ok(ExchangeResponse::Err("Invalid signature".into()));
                }
                return Err(INVALID);
            }
        };
        request.action.validate()?;
        Ok(
            match signing::verify(request, &v["action"], self.0.network())
                .and_then(|a| self.0.execute(a))
            {
                Ok(value) => ExchangeResponse::Ok(value),
                Err(e) => ExchangeResponse::Err(e.into()),
            },
        )
    }
}
