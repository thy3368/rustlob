#![expect(
    clippy::disallowed_methods,
    reason = "离线协议层使用 JSON 编解码、Tokio 宏与同步内存状态，未进入撮合热路径"
)]
pub fn error(message: &str) -> serde_json::Value {
    serde_json::json!({"status":"err","response":message})
}
