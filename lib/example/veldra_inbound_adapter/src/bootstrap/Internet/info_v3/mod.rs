//! 主网 Info 协议的离线快照。只读查询通过 provider 与 HTTP 解耦。
mod error;
mod http;
mod response;
mod service;
mod validation;
pub mod wire;

pub use error::InfoError;
pub use http::configure;
pub use response::InfoResponseV3;
pub use service::{FixtureProvider, InfoQueryProvider, InfoQueryService};
pub use wire::InfoRequestV3;

#[cfg(test)]
mod tests;
