use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

/// Hyperliquid 16-byte client order identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Cloid([u8; 16]);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CloidError {
    #[error("cloid must have a 0x prefix")]
    MissingPrefix,
    #[error("cloid must contain exactly 32 hexadecimal characters")]
    InvalidLength,
    #[error("cloid contains a non-hexadecimal character")]
    InvalidHex,
}

impl Cloid {
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    pub fn parse(value: &str) -> Result<Self, CloidError> {
        let value = value.strip_prefix("0x").ok_or(CloidError::MissingPrefix)?;
        let bytes = value.as_bytes();
        if bytes.len() != 32 {
            return Err(CloidError::InvalidLength);
        }
        let mut result = [0; 16];
        for (index, pair) in bytes.chunks_exact(2).enumerate() {
            result[index] = (hex(pair[0])? << 4) | hex(pair[1])?;
        }
        Ok(Self(result))
    }
}

fn hex(value: u8) -> Result<u8, CloidError> {
    match value {
        b'0'..=b'9' => Ok(value - b'0'),
        b'a'..=b'f' => Ok(value - b'a' + 10),
        b'A'..=b'F' => Ok(value - b'A' + 10),
        _ => Err(CloidError::InvalidHex),
    }
}

impl FromStr for Cloid {
    type Err = CloidError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::parse(value)
    }
}

impl fmt::Display for Cloid {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("0x")?;
        for byte in self.0 {
            write!(formatter, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl Serialize for Cloid {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Cloid {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Self::parse(&value).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::{Cloid, CloidError};

    #[test]
    fn validates_and_round_trips_string_serde() {
        let text = "0x000000000000000000000000000000aF";
        let value = Cloid::parse(text).unwrap();
        assert_eq!(value.to_string(), "0x000000000000000000000000000000af");
        let json = serde_json::to_string(&value).unwrap();
        assert_eq!(json, "\"0x000000000000000000000000000000af\"");
        assert_eq!(serde_json::from_str::<Cloid>(&json).unwrap(), value);
    }

    #[test]
    fn rejects_invalid_prefix_length_and_hex() {
        assert_eq!(Cloid::parse("01"), Err(CloidError::MissingPrefix));
        assert_eq!(Cloid::parse("0x01"), Err(CloidError::InvalidLength));
        assert_eq!(
            Cloid::parse("0x0000000000000000000000000000000g"),
            Err(CloidError::InvalidHex)
        );
        assert!(serde_json::from_str::<Cloid>("\"0x01\"").is_err());
    }
}
