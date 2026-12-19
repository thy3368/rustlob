use sha3::{Digest, Keccak256};

use super::eip712::address;
use super::{ExchangeRequestV5, ExchangeV5Error, msgpack};

pub(crate) fn compute(request: &ExchangeRequestV5) -> Result<[u8; 32], ExchangeV5Error> {
    let mut h = Keccak256::new();
    h.update(msgpack::encode(&request.action)?);
    h.update(request.nonce.to_be_bytes());
    if let Some(vault) = &request.vault_address {
        h.update([1]);
        h.update(&address(vault).map_err(|_| ExchangeV5Error::InvalidVaultAddress)?[12..]);
    } else {
        h.update([0]);
    }
    if let Some(expiry) = request.expires_after {
        h.update([0]);
        h.update(expiry.to_be_bytes());
    }
    Ok(h.finalize().into())
}
