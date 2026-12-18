mod error;
mod http;
mod response;
pub mod signing;
mod validation;
mod wire;
use std::sync::Arc;

use serde_json::Value;

use crate::application::*;
#[derive(Clone)]
pub struct ExchangeV5(Arc<dyn ExchangeExecutor>);
impl ExchangeV5 {
    pub fn new(inner: Arc<dyn ExchangeExecutor>) -> Self {
        Self(inner)
    }
    pub fn handle(&self, v: &Value) -> Output {
        let request = wire::parse(v)?;
        validation::validate(request.action)?;
        Ok(
            match signing::verify(request, self.0.network()).and_then(|a| self.0.execute(a)) {
                Ok(value) => value,
                Err(e) => response::error(e),
            },
        )
    }
}
