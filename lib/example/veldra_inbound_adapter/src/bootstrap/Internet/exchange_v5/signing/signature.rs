use secp256k1::ecdsa::{RecoverableSignature, RecoveryId};

use super::ExchangeV5Error::InvalidSignature;
use super::eip712::hex_word;
use super::{ExchangeV5Error, SignatureV5};
pub(super) fn parse(sig: &SignatureV5) -> Result<RecoverableSignature, ExchangeV5Error> {
    let id = match sig.v {
        27 => 0,
        28 => 1,
        _ => return Err(InvalidSignature),
    };
    let mut bytes = [0; 64];
    for (part, input) in bytes
        .as_chunks_mut::<32>()
        .0
        .iter_mut()
        .zip([&sig.r, &sig.s])
    {
        let scalar = hex_word(input)
            .filter(|s| *s != [0; 32])
            .ok_or(InvalidSignature)?;
        part.copy_from_slice(&scalar);
    }
    let id = RecoveryId::from_i32(id).map_err(|_| InvalidSignature)?;
    let parsed = RecoverableSignature::from_compact(&bytes, id).map_err(|_| InvalidSignature)?;
    let original = parsed.to_standard();
    let mut normalized = original;
    normalized.normalize_s();
    if normalized != original {
        return Err(InvalidSignature);
    }
    Ok(parsed)
}
