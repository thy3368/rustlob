use serde::{Deserialize, Serialize};

pub use crate::application::exchange::*;
mod action;
pub use action::*;
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExchangeRequest {
    pub action: ExchangeAction,
    pub nonce: Nonce,
    pub signature: Signature,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault_address: Option<Address>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_after: Option<TimestampMs>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Signature {
    pub r: SignatureScalar,
    pub s: SignatureScalar,
    pub v: RecoveryId,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "u8")]
pub struct RecoveryId(u8);
impl RecoveryId {
    pub fn parity(&self) -> u8 {
        match self.0 {
            27 | 0 => 0,
            _ => 1,
        }
    }
}
impl TryFrom<u8> for RecoveryId {
    type Error = &'static str;
    fn try_from(n: u8) -> Result<Self, Self::Error> {
        match n {
            0 | 1 | 27 | 28 => Ok(Self(n)),
            _ => Err("Invalid recovery ID"),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum HyperliquidChain {
    Mainnet,
    Testnet,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct SignatureChainId(String);
impl TryFrom<String> for SignatureChainId {
    type Error = &'static str;
    fn try_from(v: String) -> Result<Self, Self::Error> {
        u64::from_str_radix(v.strip_prefix("0x").ok_or("Invalid chain")?, 16)
            .map_err(|_| "Invalid chain")?;
        Ok(Self(v))
    }
}
