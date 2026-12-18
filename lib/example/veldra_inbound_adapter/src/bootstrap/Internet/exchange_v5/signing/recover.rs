use std::sync::LazyLock;

use secp256k1::{Message, Secp256k1, VerifyOnly};

use super::eip712::hash;
use super::{
    ExchangeRequestV5, ExchangeV5Error, Network, SigningScheme, l1, signature, user_signed,
};

static CONTEXT: LazyLock<Secp256k1<VerifyOnly>> = LazyLock::new(Secp256k1::verification_only);
#[derive(Debug)]
pub struct RecoveredExchangeRequestV5 {
    pub request: ExchangeRequestV5,
    pub signer: [u8; 20],
    pub digest: [u8; 32],
}

/// 仅恢复签名身份。账户权限、时效与 nonce 去重必须由 core 在执行前检查。
pub fn recover_exchange_request(
    request: ExchangeRequestV5,
    network: Network,
) -> Result<RecoveredExchangeRequestV5, ExchangeV5Error> {
    if request.nonce == 0 {
        return Err(ExchangeV5Error::InvalidNonce);
    }
    if request.expires_after == Some(0) {
        return Err(ExchangeV5Error::InvalidExpiresAfter);
    }
    let scheme = request.action.signing_scheme()?;
    let sig = signature::parse(&request.signature)?;
    let digest = match scheme {
        SigningScheme::L1 => l1::digest(&request, network)?,
        SigningScheme::UserSigned => user_signed::digest(&request, network)?,
    };
    let key = CONTEXT
        .recover_ecdsa(&Message::from_digest(digest), &sig)
        .map_err(|_| ExchangeV5Error::InvalidSignature)?;
    let mut signer = [0; 20];
    signer.copy_from_slice(&hash(&key.serialize_uncompressed()[1..])[12..]);
    Ok(RecoveredExchangeRequestV5 {
        request,
        signer,
        digest,
    })
}
