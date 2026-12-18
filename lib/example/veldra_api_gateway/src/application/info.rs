use super::Output;
pub trait InfoProvider: Send + Sync {
    fn query(&self, request: &serde_json::Value) -> Output;
}
