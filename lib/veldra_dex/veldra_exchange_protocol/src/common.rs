#![expect(
    clippy::disallowed_macros,
    reason = "地址值类型仅在离线协议编码时格式化十六进制"
)]
use super::*;
macro_rules! number {
($($name:ident:$ty:ty),*)=>{$(
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct $name(pub $ty);
)*}}
number!(Nonce:u64,TimestampMs:u64,AssetId:u64,OrderId:u64,TwapId:u64,Wei:u64,UsdMicros:u64,MarginDelta:i64);
pub type ProtocolNumber = serde_json::Number;
macro_rules! text {
($($name:ident),*)=>{$(
#[derive(Debug,Clone,PartialEq,Serialize,Deserialize)]
#[serde(transparent)]
pub struct $name(pub String);
)*}}
text!(Price, Size, Amount);
macro_rules! fixed_hex {
    ($name:ident,$n:literal,$pad:literal) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct $name(pub [u8; $n]);
        impl std::str::FromStr for $name {
            type Err = &'static str;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                let h = s.strip_prefix("0x").ok_or("Missing hex prefix")?;
                if h.is_empty() || h.len() > 2 * $n || (!$pad && h.len() != 2 * $n) {
                    return Err("Invalid hex length");
                }
                let mut buf = [0; $n];
                hex::decode_to_slice(format!("{h:0>width$}", width = 2 * $n), &mut buf)
                    .map_err(|_| "Invalid hex")?;
                Ok(Self(buf))
            }
        }
        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "0x{}", hex::encode(self.0))
            }
        }
        impl Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.collect_str(self)
            }
        }
        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                String::deserialize(d)?
                    .parse()
                    .map_err(serde::de::Error::custom)
            }
        }
    };
}
fixed_hex!(Address, 20, false);
fixed_hex!(Cloid, 16, false);
fixed_hex!(SignatureScalar, 32, true);
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SubAccount(pub Option<Address>);
impl TryFrom<String> for SubAccount {
    type Error = &'static str;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        Ok(Self(if s.is_empty() { None } else { Some(s.parse()?) }))
    }
}
impl From<SubAccount> for String {
    fn from(v: SubAccount) -> Self {
        v.0.map(|a| a.to_string()).unwrap_or_default()
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct HexData(String);
impl TryFrom<String> for HexData {
    type Error = &'static str;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        hex::decode(s.strip_prefix("0x").ok_or("Invalid data")?).map_err(|_| "Invalid data")?;
        Ok(Self(s))
    }
}
