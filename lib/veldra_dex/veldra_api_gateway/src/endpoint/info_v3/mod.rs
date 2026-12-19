mod error;
mod http;
pub(crate) mod response;
mod validation;
pub(crate) mod wire;

use std::sync::Arc;

use serde_json::Value;

use crate::application::*;
#[derive(Clone)]
pub struct InfoV3(Arc<dyn InfoProvider>);
impl InfoV3 {
    pub fn new(inner: Arc<dyn InfoProvider>) -> Self {
        Self(inner)
    }
    pub fn handle(&self, v: &Value) -> Output {
        validation::validate(v)?;
        self.0.query(v)
    }
}
