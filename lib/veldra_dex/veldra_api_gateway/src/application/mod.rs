#![expect(
    clippy::disallowed_methods,
    reason = "离线协议层使用 JSON 编解码、Tokio 宏与同步内存状态，未进入撮合热路径"
)]
pub mod event_source;
pub mod exchange;
pub mod info;
pub use event_source::*;
pub use exchange::*;
pub use info::*;
pub type Output = Result<serde_json::Value, &'static str>;
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
