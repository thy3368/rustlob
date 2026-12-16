use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use thiserror::Error;

/// Example entity context 的业务参与方标识。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PartyId {
    bytes: [u8; Self::MAX_LEN],
    len: u8,
}

impl Default for PartyId {
    fn default() -> Self {
        Self {
            bytes: [0; Self::MAX_LEN],
            len: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum PartyIdError {
    #[error("party id is {length} bytes, exceeding the maximum of {max} bytes")]
    TooLong { length: usize, max: usize },
}

impl PartyId {
    pub const MAX_LEN: usize = 42;

    pub fn new(value: &str) -> Result<Self, PartyIdError> {
        let len = value.len();
        if len > Self::MAX_LEN {
            return Err(PartyIdError::TooLong {
                length: len,
                max: Self::MAX_LEN,
            });
        }

        let mut bytes = [0; Self::MAX_LEN];
        bytes[..len].copy_from_slice(value.as_bytes());
        Ok(Self {
            bytes,
            len: len as u8,
        })
    }

    pub fn as_str(&self) -> &str {
        // 仅能通过已验证 UTF-8 的 `str` 构造，且不暴露可变字节视图。
        unsafe { std::str::from_utf8_unchecked(&self.bytes[..usize::from(self.len)]) }
    }
}

impl TryFrom<String> for PartyId {
    type Error = PartyIdError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(&value)
    }
}

impl TryFrom<&str> for PartyId {
    type Error = PartyIdError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl FromStr for PartyId {
    type Err = PartyIdError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::new(value)
    }
}

impl AsRef<str> for PartyId {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for PartyId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl Serialize for PartyId {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for PartyId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Self::new(&value).map_err(de::Error::custom)
    }
}

/// 定位一个已经存在的订单。
///
/// 现货改单支持用 Hyperliquid numeric `oid` 或 `cloid` 查找原订单。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum OrderId {
    Oid(u64),
    Cloid(String),
}

impl Default for OrderId {
    fn default() -> Self {
        Self::Oid(0)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{PartyId, PartyIdError};

    #[test]
    fn party_id_is_a_string_value_object() {
        let alice = PartyId::new("alice").unwrap();
        let bob = PartyId::new("bob").unwrap();

        assert_eq!(alice.as_ref(), "alice");
        assert_eq!(alice.to_string(), "alice");
        assert!(alice < bob);
        assert!(HashSet::from([alice]).contains(&alice));
        assert_eq!(serde_json::to_string(&alice).unwrap(), r#""alice""#);
        assert_eq!(
            serde_json::from_str::<PartyId>(r#""alice""#).unwrap(),
            alice
        );
    }

    #[test]
    fn party_id_enforces_utf8_byte_limit() {
        assert_eq!(
            PartyId::new(&"a".repeat(42)).unwrap().as_ref(),
            "a".repeat(42)
        );
        assert_eq!(
            PartyId::new(&"a".repeat(43)),
            Err(PartyIdError::TooLong {
                length: 43,
                max: 42
            })
        );
        assert!(PartyId::new(&"界".repeat(14)).is_ok());
        assert_eq!(
            PartyId::new(&format!("{}a", "界".repeat(14))),
            Err(PartyIdError::TooLong {
                length: 43,
                max: 42
            })
        );
    }

    #[test]
    fn party_id_is_copy_and_has_no_drop_glue() {
        const _: () = assert!(!std::mem::needs_drop::<PartyId>());
        let empty = PartyId::default();
        let copied = empty;
        assert_eq!(copied.as_ref(), "");
        assert!(!std::mem::needs_drop::<PartyId>());
    }

    #[test]
    fn serde_preserves_string_wire_format_and_rejects_overlong_values() {
        let max = PartyId::new(&"a".repeat(42)).unwrap();
        let json = serde_json::to_string(&max).unwrap();
        assert_eq!(serde_json::from_str::<PartyId>(&json).unwrap(), max);
        assert!(serde_json::from_str::<PartyId>(&format!(r#""{}""#, "a".repeat(43))).is_err());
    }
}
