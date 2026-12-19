#![expect(
    clippy::disallowed_types,
    reason = "仅在协议入口同步更新 nonce 集合，锁内无共识等待"
)]
use std::collections::BTreeSet;
use std::sync::Mutex;

use example_veldra_api_gateway::application::{Address, Nonce, SigningContext, SigningKind};

#[derive(Default)]
pub(super) struct Nonces(Mutex<BTreeSet<u64>>);
impl Nonces {
    pub fn authorize(
        &self,
        buyer: &str,
        signing: &SigningContext,
        nonce: Nonce,
        vault: Option<Address>,
        kind: SigningKind,
    ) -> Result<(), &'static str> {
        if !buyer.eq_ignore_ascii_case(&signing.signer.to_string())
            || vault.is_some()
            || !signing.cosigners.is_empty()
        {
            return Err("Unauthorized buyer");
        }
        let t = example_veldra_api_gateway::application::now();
        if nonce.0 <= t.saturating_sub(172800000) || nonce.0 >= t.saturating_add(86400000) {
            return Err("Invalid nonce");
        }
        if kind == SigningKind::UserSigned {
            return Err("Unsupported user signed action");
        }
        let mut seen = self.0.lock().map_err(|_| "Nonce store unavailable")?;
        if (seen.len() == 100 && seen.first().is_some_and(|v| *v >= nonce.0))
            || !seen.insert(nonce.0)
        {
            return Err("Duplicate or stale nonce");
        }
        if seen.len() > 100 {
            seen.pop_first();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejected_signing_context_does_not_consume_nonce() {
        let nonces = Nonces::default();
        let signer = Address([1; 20]);
        let other = Address([2; 20]);
        let buyer = signer.to_string();
        let nonce = Nonce(example_veldra_api_gateway::application::now());
        let authorize = |signer, cosigners, vault, kind| {
            nonces.authorize(
                &buyer,
                &SigningContext { signer, cosigners },
                nonce,
                vault,
                kind,
            )
        };
        for (account, cosigners, vault) in [
            (other, vec![], None),
            (signer, vec![other], None),
            (signer, vec![], Some(other)),
        ] {
            assert_eq!(
                authorize(account, cosigners, vault, SigningKind::L1),
                Err("Unauthorized buyer")
            );
        }
        assert_eq!(
            authorize(signer, vec![], None, SigningKind::UserSigned),
            Err("Unsupported user signed action")
        );
        assert_eq!(authorize(signer, vec![], None, SigningKind::L1), Ok(()));
        assert_eq!(
            authorize(signer, vec![], None, SigningKind::L1),
            Err("Duplicate or stale nonce")
        );
    }

    #[test]
    fn nonce_window_keeps_last_hundred_entries() {
        let nonces = Nonces::default();
        let signer = Address([1; 20]);
        let buyer = signer.to_string();
        let signing = SigningContext {
            signer,
            cosigners: vec![],
        };
        let start = example_veldra_api_gateway::application::now();
        let authorize = |n| nonces.authorize(&buyer, &signing, Nonce(n), None, SigningKind::L1);
        for n in start..start + 100 {
            assert_eq!(authorize(n), Ok(()));
        }
        assert_eq!(authorize(start - 1), Err("Duplicate or stale nonce"));
        assert_eq!(authorize(start + 100), Ok(()));
        assert_eq!(authorize(start), Err("Duplicate or stale nonce"));
        assert_eq!(authorize(start + 1), Err("Duplicate or stale nonce"));
    }
}
