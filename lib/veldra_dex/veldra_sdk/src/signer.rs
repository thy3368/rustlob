#![allow(
    clippy::disallowed_macros,
    reason = "Ethereum 地址格式遵循协议要求的 0x 十六进制表示"
)]

use k256::ecdsa::SigningKey;
use veldra_exchange_protocol::{RecoveryId, Signature, SignatureScalar};

pub trait Signer: Send + Sync {
    fn address(&self) -> String;
    fn sign_digest(&self, digest: [u8; 32]) -> Result<Signature, &'static str>;
}

pub struct LocalSigner(SigningKey);

impl LocalSigner {
    pub fn from_hex(secret: &str) -> Result<Self, &'static str> {
        let secret = secret.strip_prefix("0x").unwrap_or(secret);
        let bytes = hex::decode(secret).map_err(|_| "invalid private key")?;
        let key = SigningKey::from_slice(&bytes).map_err(|_| "invalid private key")?;
        Ok(Self(key))
    }
}

impl Signer for LocalSigner {
    fn address(&self) -> String {
        use sha3::{Digest, Keccak256};
        let encoded = self.0.verifying_key().to_encoded_point(false);
        let Some(public_key) = encoded.as_bytes().get(1..) else {
            return String::from("0x");
        };
        let hash = Keccak256::digest(public_key);
        let Some(address) = hash.get(12..) else {
            return String::from("0x");
        };
        format!("0x{}", hex::encode(address))
    }

    fn sign_digest(&self, digest: [u8; 32]) -> Result<Signature, &'static str> {
        let (sig, recovery) = self
            .0
            .sign_prehash_recoverable(&digest)
            .map_err(|_| "signing failed")?;
        Ok(Signature {
            r: SignatureScalar(sig.r().to_bytes().into()),
            s: SignatureScalar(sig.s().to_bytes().into()),
            v: RecoveryId::try_from(
                recovery
                    .to_byte()
                    .checked_add(27)
                    .ok_or("invalid recovery id")?,
            )
            .map_err(|_| "invalid recovery id")?,
        })
    }
}
