mod error;
mod http;
pub mod response {
    pub use veldra_exchange_protocol::{ExchangeResponse, ExchangeResult};
    pub type ExchangeSuccess = ExchangeResult;
}
pub mod signing;
pub mod wire {
    pub use veldra_exchange_protocol::*;
}

use std::sync::Arc;

pub use response::ExchangeResponse;
pub use wire::{ExchangeAction, ExchangeRequest};

use crate::application::{ExchangeExecutor, Output};
use crate::endpoint::INVALID;

#[derive(Clone)]
pub struct ExchangeV5(Arc<dyn ExchangeExecutor>);
impl ExchangeV5 {
    pub fn new(inner: Arc<dyn ExchangeExecutor>) -> Self {
        Self(inner)
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "网关在协议边界解析 JSON 请求，未进入撮合热路径"
    )]
    pub fn handle_bytes(&self, body: &[u8]) -> Output {
        let request = serde_json::from_slice(body).map_err(|_| INVALID)?;
        let response = self.handle_request(request)?;
        serde_json::to_value(response).map_err(|_| INVALID)
    }

    fn handle_request(&self, request: ExchangeRequest) -> Result<ExchangeResponse, &'static str> {
        let action = request.parse_action()?;
        action.validate()?;
        let result = signing::verify(&request, &action, self.0.network()).and_then(|signing| {
            let action = match action {
                ExchangeAction::MultiSig(m) => m.payload.action,
                action => action,
            };
            self.0
                .execute(action, signing, request.nonce, request.vault_address)
        });
        Ok(match result {
            Ok(value) => ExchangeResponse::Ok(value),
            Err(error) => ExchangeResponse::Err(error.into()),
        })
    }
}
