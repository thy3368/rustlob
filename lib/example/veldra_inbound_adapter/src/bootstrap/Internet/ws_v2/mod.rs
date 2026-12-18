//! Hyperliquid 公网 WebSocket 客户端 v2。
//! 调用方持续轮询 `recv`，并在断线后决定是否重连、重订阅或重发。
//! 解码后的行情快照和增量交由调用方维护。

mod account;
mod client;
mod compression;
mod event;
mod market;
mod request;

pub use account::*;
pub use client::*;
pub use event::*;
pub use market::*;
pub use request::*;

#[cfg(test)]
mod tests;
