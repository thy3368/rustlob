use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

/// 定位一个已经存在的订单。
///
/// 现货改单支持用 Hyperliquid numeric `oid` 或 `cloid` 查找原订单。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderId {
    Oid(u64),
    Cloid(common_entity::Cloid),
}

impl Serialize for OrderId {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        #[derive(Serialize)]
        enum Repr<'a> {
            Oid(u64),
            Cloid(&'a common_entity::Cloid),
        }
        match self {
            Self::Oid(oid) => Repr::Oid(*oid).serialize(serializer),
            Self::Cloid(cloid) => Repr::Cloid(cloid).serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for OrderId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        enum Repr {
            Oid(u64),
            Cloid(String),
        }
        match Repr::deserialize(deserializer)? {
            Repr::Oid(oid) => Ok(Self::Oid(oid)),
            Repr::Cloid(value) => Self::cloid(&value).map_err(de::Error::custom),
        }
    }
}

impl Default for OrderId {
    fn default() -> Self {
        Self::Oid(0)
    }
}

impl OrderId {
    pub fn cloid(value: &str) -> Result<Self, common_entity::CloidError> {
        common_entity::Cloid::parse(value).map(Self::Cloid)
    }
}

impl fmt::Display for OrderId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Oid(value) => value.fmt(formatter),
            Self::Cloid(value) => value.fmt(formatter),
        }
    }
}

#[cfg(test)]
mod order_id_tests {
    use super::OrderId;

    #[test]
    fn tagged_serde_preserves_string_wire_format_and_validates_cloid() {
        let value = OrderId::cloid("0x00000000000000000000000000000001").unwrap();
        let json = serde_json::to_string(&value).unwrap();
        assert_eq!(json, r#"{"Cloid":"0x00000000000000000000000000000001"}"#);
        assert_eq!(serde_json::from_str::<OrderId>(&json).unwrap(), value);
        assert!(serde_json::from_str::<OrderId>(r#"{"Cloid":"short"}"#).is_err());
    }
}
