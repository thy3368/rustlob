#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "离线协议层使用 JSON 编解码、Tokio 宏与同步内存状态，未进入撮合热路径"
)]
use serde_json::{Value, json};
pub use veldra_exchange_protocol::signing::{
    action_hash, agent_digest, digest, message_pack, recover,
};
use veldra_exchange_protocol::signing::{chain_name, multi_sig_user_digest, recover_typed};

use super::wire::{self, ExchangeAction, SigningKind};
use crate::Network;
use crate::application::{SigningContext, now};

const BAD: &str = "Invalid signature";

/// 原始对象仅用于签名摘要，字段顺序及数字文本不能经过 DTO 重排。
pub(super) fn verify(
    request: &wire::ExchangeRequest,
    action: &ExchangeAction,
    net: Network,
) -> Result<SigningContext, &'static str> {
    let raw: Value = serde_json::from_str(request.action.get()).map_err(|_| BAD)?;
    let nonce = request.nonce.0;
    let expires = request.expires_after.map(|x| x.0);
    let vault_text = request.vault_address.map(|v| v.to_string());
    let vault = vault_text.as_deref();
    if expires.is_some_and(|e| e <= now()) {
        return Err("Action expired");
    }
    let mut cosigners = Vec::new();
    let signer = if let ExchangeAction::MultiSig(m) = action {
        let mut body = raw;
        body.as_object_mut().ok_or(BAD)?.shift_remove("type");
        let h = action_hash(&body, vault, nonce, expires)?;
        let envelope = json!({
            "type": "multiSig",
            "hyperliquidChain": chain_name(net),
            "signatureChainId": m.signature_chain_id,
            "nonce": nonce,
            "multiSigActionHash": format!("0x{}", hex::encode(h)),
        });
        let outer = recover_typed(
            digest(&envelope, net, None, nonce, None)?,
            &request.signature,
        )?;
        let user = m.payload.multi_sig_user;
        if m.payload.outer_signer.to_string() != outer {
            return Err(BAD);
        }
        let action = &body["payload"]["action"];
        let d = if m.payload.action.signing_kind() == SigningKind::UserSigned {
            if expires.is_some() || vault.is_some() {
                return Err(BAD);
            }
            let mut inner = action.clone();
            if inner["type"] == "userSetAbstraction" {
                inner["abstraction"] = json!(match inner["abstraction"].as_str() {
                    Some("i") => "disabled",
                    Some("u") => "unifiedAccount",
                    Some("p") => "portfolioMargin",
                    _ => return Err(BAD),
                });
            }
            inner["payloadMultiSigUser"] = json!(user);
            inner["outerSigner"] = json!(outer);
            multi_sig_user_digest(&inner, net, nonce)?
        } else {
            digest(&json!([user, outer, action]), net, vault, nonce, expires)?
        };
        for signature in &m.signatures {
            let addr = recover_typed(d, signature)?.parse()?;
            if cosigners.contains(&addr) {
                return Err(BAD);
            }
            cosigners.push(addr);
        }
        user
    } else {
        let hash = match action.signing_kind() {
            SigningKind::UserSigned => digest(&raw, net, vault, nonce, expires)?,
            SigningKind::L1 => agent_digest(action_hash(&raw, vault, nonce, expires)?, net),
            SigningKind::MultiSig => return Err(BAD),
        };
        recover_typed(hash, &request.signature)?.parse()?
    };
    Ok(SigningContext { signer, cosigners })
}
