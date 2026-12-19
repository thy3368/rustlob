#![expect(
    clippy::disallowed_types,
    reason = "仅在协议入口同步更新 nonce 集合，锁内无共识等待"
)]
use std::collections::BTreeSet;
use std::sync::Mutex;

use example_veldra_api_gateway::application::VerifiedAction;
use example_veldra_api_gateway::application::exchange::SigningKind;
#[derive(Default)]
pub(super) struct Nonces(Mutex<BTreeSet<u64>>);
impl Nonces {
    pub fn authorize(&self, buyer: &str, r: &VerifiedAction) -> Result<(), &'static str> {
        if !buyer.eq_ignore_ascii_case(&r.signer.to_string())
            || r.vault.is_some()
            || !r.cosigners.is_empty()
        {
            return Err("Unauthorized buyer");
        }
        let t = example_veldra_api_gateway::application::now();
        if r.nonce.0 <= t.saturating_sub(172800000) || r.nonce.0 >= t.saturating_add(86400000) {
            return Err("Invalid nonce");
        }
        if r.action.kind().signing_kind() == SigningKind::UserSigned {
            return Err("Unsupported user signed action");
        }
        let mut seen = self.0.lock().map_err(|_| "Nonce store unavailable")?;
        if (seen.len() == 100 && seen.first().is_some_and(|v| *v >= r.nonce.0))
            || !seen.insert(r.nonce.0)
        {
            return Err("Duplicate or stale nonce");
        }
        if seen.len() > 100 {
            seen.pop_first();
        }
        Ok(())
    }
}
