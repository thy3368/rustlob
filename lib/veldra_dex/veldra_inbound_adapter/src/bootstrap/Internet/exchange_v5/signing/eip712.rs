use sha3::{Digest, Keccak256};

use super::ExchangeV5Error;
pub(super) type Word = [u8; 32];
pub(super) fn hash(bytes: impl AsRef<[u8]>) -> Word {
    Keccak256::digest(bytes).into()
}
pub(super) fn number(n: u64) -> Word {
    let mut word = [0; 32];
    word[24..].copy_from_slice(&n.to_be_bytes());
    word
}
pub(super) fn address(s: &str) -> Result<Word, ExchangeV5Error> {
    let mut word = [0; 32];
    let raw = s
        .strip_prefix("0x")
        .ok_or(ExchangeV5Error::InvalidPayload)?;
    hex::decode_to_slice(raw, &mut word[12..]).map_err(|_| ExchangeV5Error::InvalidPayload)?;
    Ok(word)
}
pub(super) fn hex_word(s: &str) -> Option<Word> {
    let raw = s.strip_prefix("0x")?;
    if raw.is_empty() || raw.len() > 64 {
        return None;
    }
    let mut padded = [b'0'; 64];
    padded
        .get_mut(64usize.checked_sub(raw.len())?..)?
        .copy_from_slice(raw.as_bytes());
    let mut result = [0; 32];
    hex::decode_to_slice(padded, &mut result).ok()?;
    Some(result)
}
pub(super) fn structure(schema: &str, fields: &[Word]) -> Word {
    let mut h = Keccak256::new();
    h.update(hash(schema));
    for field in fields {
        h.update(field)
    }
    h.finalize().into()
}
pub(super) fn typed_digest(name: &str, chain: Word, body: Word) -> Word {
    let domain = structure(
        "EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)",
        &[hash(name), hash("1"), chain, [0; 32]],
    );
    Keccak256::new()
        .chain_update([0x19, 1])
        .chain_update(domain)
        .chain_update(body)
        .finalize()
        .into()
}
