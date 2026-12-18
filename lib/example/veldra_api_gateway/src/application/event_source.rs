use super::Output;
pub trait EventSource: Send + Sync {
    fn event(&self, subscription: &serde_json::Value, sequence: u64) -> Output;
}
