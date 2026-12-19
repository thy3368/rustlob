use serde::de::Error;
use serde::{Deserialize, Deserializer};

#[derive(Debug, PartialEq, Eq)]
pub struct HexId<const N: usize>(pub [u8; N]);
impl<'de, const N: usize> Deserialize<'de> for HexId<N> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        let mut bytes = [0; N];
        hex::decode_to_slice(s.strip_prefix("0x").unwrap_or(&s), &mut bytes)
            .map_err(D::Error::custom)?;
        Ok(Self(bytes))
    }
}
pub type Address = HexId<20>;
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum OrderId {
    Numeric(u64),
    Cloid(HexId<16>),
}

#[derive(Debug, Deserialize)]
pub struct Account {
    pub user: Address,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserRange {
    pub user: Address,
    pub start_time: u64,
    pub end_time: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CandleRequest {
    pub coin: String,
    pub interval: String,
    pub start_time: u64,
    pub end_time: Option<u64>,
}
