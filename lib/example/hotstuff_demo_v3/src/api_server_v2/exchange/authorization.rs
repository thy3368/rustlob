#![expect(
    clippy::disallowed_types,
    reason = "仅在协议入口同步更新 nonce 集合，锁内无共识等待"
)]
use std::collections::BTreeSet;
use std::sync::Mutex;

use example_veldra_api_gateway::application::{VerifiedAction, now};

#[derive(Default)]
pub(super) struct Nonces(Mutex<BTreeSet<u64>>);
impl Nonces {
    pub fn authorize(&self, buyer: &str, r: &VerifiedAction<'_>) -> Result<(), &'static str> {
        if !buyer.eq_ignore_ascii_case(&r.signer) || r.vault.is_some() || !r.cosigners.is_empty() {
            return Err("Unauthorized buyer");
        }
        let t = now();
        if r.nonce <= t.saturating_sub(172800000) || r.nonce >= t.saturating_add(86400000) {
            return Err("Invalid nonce");
        }
        let mut seen = self.0.lock().map_err(|_| "Nonce store unavailable")?;
        if (seen.len() == 100 && seen.first().is_some_and(|v| *v >= r.nonce))
            || !seen.insert(r.nonce)
        {
            return Err("Duplicate or stale nonce");
        }
        if seen.len() > 100 {
            seen.pop_first();
        }
        Ok(())
    }
}
