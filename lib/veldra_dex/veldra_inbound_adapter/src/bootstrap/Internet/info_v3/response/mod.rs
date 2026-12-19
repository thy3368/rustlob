use actix_web::web::Bytes;
use serde::Serialize;

use super::InfoError;
pub(super) mod common;
#[allow(
    clippy::disallowed_methods,
    reason = "Serde flatten 在首次解析静态元数据时生成 Vec::new"
)]
pub(super) mod perpetuals;
pub(super) mod spot;

/// 不可变快照直接借用静态字节，动态结果只编码一次。
#[derive(Debug)]
pub struct InfoResponseV3(pub Bytes);
pub(super) type Reply = Result<InfoResponseV3, InfoError>;

impl InfoResponseV3 {
    pub fn encode(value: &impl Serialize) -> Reply {
        serde_json::to_vec(value)
            .map(|v| Self(v.into()))
            .map_err(|_| InfoError::Unavailable)
    }
    pub(super) fn fixed(json: &'static str) -> Self {
        Self(Bytes::from_static(json.as_bytes()))
    }
}
pub(super) fn parse<T: serde::de::DeserializeOwned>(raw: &str) -> Result<T, InfoError> {
    serde_json::from_str(raw).map_err(|_| InfoError::Unavailable)
}
