#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "离线协议层使用 JSON 编解码、Tokio 宏与同步内存状态，未进入撮合热路径"
)]
use k256::ecdsa::{RecoveryId, Signature, VerifyingKey};
use serde_json::{Value, json};
use sha3::{Digest, Keccak256};

use super::wire::{self, ExchangeAction, SigningKind};
use crate::Network;
use crate::application::{VerifiedAction, now};
use crate::endpoint::address;
type Word = [u8; 32];
type Result<T> = std::result::Result<T, &'static str>;
const BAD: &str = "Invalid signature";
fn hash(input: impl AsRef<[u8]>) -> Word {
    Keccak256::digest(input).into()
}
fn number(n: u64) -> Word {
    let mut w = [0; 32];
    w[24..].copy_from_slice(&n.to_be_bytes());
    w
}
fn bytes(s: &str) -> Result<Word> {
    let h = s.strip_prefix("0x").ok_or(BAD)?;
    if h.is_empty() || h.len() > 64 {
        return Err(BAD);
    }
    let mut w = [0; 32];
    hex::decode_to_slice(format!("{h:0>64}"), &mut w).map_err(|_| BAD)?;
    Ok(w)
}
/// 直接编码 JSON 标量。避免 workspace 开启 arbitrary_precision 后把数字编码成私有结构。
pub fn message_pack(action: &Value) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(256);
    encode(action, &mut out)?;
    Ok(out)
}

fn encode(v: &Value, out: &mut Vec<u8>) -> Result<()> {
    use rmp::encode as mp;
    match v {
        Value::Null => mp::write_nil(out).map_err(|_| BAD)?,
        Value::Bool(b) => mp::write_bool(out, *b).map_err(|_| BAD)?,
        Value::String(s) => mp::write_str(out, s).map_err(|_| BAD)?,
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                mp::write_uint(out, u).map_err(|_| BAD)?;
            } else if let Some(i) = n.as_i64() {
                mp::write_sint(out, i).map_err(|_| BAD)?;
            } else if n.is_f64() {
                mp::write_f64(out, n.as_f64().ok_or(BAD)?).map_err(|_| BAD)?;
            } else {
                return Err(BAD);
            }
        }
        Value::Array(items) => {
            mp::write_array_len(out, items.len().try_into().map_err(|_| BAD)?).map_err(|_| BAD)?;
            for item in items {
                encode(item, out)?
            }
        }
        Value::Object(fields) => {
            mp::write_map_len(out, fields.len().try_into().map_err(|_| BAD)?).map_err(|_| BAD)?;
            for (key, value) in fields {
                mp::write_str(out, key).map_err(|_| BAD)?;
                encode(value, out)?
            }
        }
    }
    Ok(())
}
pub fn action_hash(
    a: &Value,
    vault: Option<&str>,
    nonce: u64,
    expires: Option<u64>,
) -> Result<Word> {
    let mut b = message_pack(a)?;
    b.extend(nonce.to_be_bytes());
    b.push(u8::from(vault.is_some()));
    if let Some(v) = vault {
        if !address(v) {
            return Err(BAD);
        }
        b.extend(&bytes(v)?[12..])
    }
    if let Some(e) = expires {
        b.push(0);
        b.extend(e.to_be_bytes())
    }
    Ok(hash(b))
}
fn typed(domain: &str, chain: u64, words: &[Word]) -> Word {
    let separator=hash([hash("EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)"),hash(domain),hash("1"),number(chain),[0;32]].concat());
    hash([&[25, 1][..], &separator, &hash(words.concat())].concat())
}
pub fn agent_digest(id: Word, net: Network) -> Word {
    typed(
        "Exchange",
        1337,
        &[
            hash("Agent(string source,bytes32 connectionId)"),
            hash(if net == Network::Mainnet { "a" } else { "b" }),
            id,
        ],
    )
}
pub fn recover(digest: Word, s: &Value) -> Result<String> {
    let signature = wire::Signature::deserialize(s).map_err(|_| BAD)?;
    recover_typed(digest, &signature)
}
use serde::Deserialize;
fn recover_typed(digest: Word, s: &wire::Signature) -> Result<String> {
    let v = s.v.parity();
    let signature = Signature::from_scalars(s.r.0, s.s.0).map_err(|_| BAD)?;
    if signature.normalize_s().is_some() {
        return Err(BAD);
    }
    let key = VerifyingKey::recover_from_prehash(
        &digest,
        &signature,
        RecoveryId::from_byte(v).ok_or(BAD)?,
    )
    .map_err(|_| BAD)?;
    Ok(format!(
        "0x{}",
        hex::encode(&hash(&key.to_encoded_point(false).as_bytes()[1..])[12..])
    ))
}
fn schema(kind: &str) -> Option<(&'static str, &'static str)> {
    Some(match kind {
        "usdSend" => ("UsdSend", "string destination,string amount,uint64 time"),
        "withdraw3" => ("Withdraw", "string destination,string amount,uint64 time"),
        "spotSend" => (
            "SpotSend",
            "string destination,string token,string amount,uint64 time",
        ),
        "usdClassTransfer" => ("UsdClassTransfer", "string amount,bool toPerp,uint64 nonce"),
        "sendAsset" => (
            "SendAsset",
            "string destination,string sourceDex,string destinationDex,string token,string amount,string fromSubAccount,uint64 nonce",
        ),
        "sendToEvmWithData" => (
            "SendToEvmWithData",
            "string token,string amount,string sourceDex,string destinationRecipient,string addressEncoding,uint64 destinationChainId,uint64 gasLimit,bytes data,uint64 nonce",
        ),
        "approveAgent" => (
            "ApproveAgent",
            "address agentAddress,string agentName,uint64 nonce",
        ),
        "approveBuilderFee" => (
            "ApproveBuilderFee",
            "string maxFeeRate,address builder,uint64 nonce",
        ),
        "tokenDelegate" => (
            "TokenDelegate",
            "address validator,uint64 wei,bool isUndelegate,uint64 nonce",
        ),
        "cDeposit" => ("CDeposit", "uint64 wei,uint64 nonce"),
        "cWithdraw" => ("CWithdraw", "uint64 wei,uint64 nonce"),
        "userDexAbstraction" => (
            "UserDexAbstraction",
            "address user,bool enabled,uint64 nonce",
        ),
        "userSetAbstraction" => (
            "UserSetAbstraction",
            "address user,string abstraction,uint64 nonce",
        ),
        "convertToMultiSigUser" => ("ConvertToMultiSigUser", "string signers,uint64 nonce"),
        "multiSig" => ("SendMultiSig", "bytes32 multiSigActionHash,uint64 nonce"),
        _ => return None,
    })
}
pub(crate) fn is_user(kind: &str) -> bool {
    schema(kind).is_some()
}
fn chain_name(net: Network) -> &'static str {
    if net == Network::Mainnet {
        "Mainnet"
    } else {
        "Testnet"
    }
}
fn user_digest(a: &Value, net: Network, nonce: u64, multi: bool) -> Result<Word> {
    let (name, fields) = schema(a["type"].as_str().ok_or(BAD)?).ok_or(BAD)?;
    if a["hyperliquidChain"] != chain_name(net)
        || a.get("nonce")
            .or_else(|| a.get("time"))
            .and_then(Value::as_u64)
            != Some(nonce)
    {
        return Err("Invalid chain or nonce");
    }
    let chain = u64::from_str_radix(
        a["signatureChainId"]
            .as_str()
            .and_then(|s| s.strip_prefix("0x"))
            .ok_or(BAD)?,
        16,
    )
    .map_err(|_| BAD)?;
    let extra = if multi {
        "address payloadMultiSigUser,address outerSigner,"
    } else {
        ""
    };
    let spec = format!("string hyperliquidChain,{extra}{fields}");
    let mut words = vec![hash(format!("HyperliquidTransaction:{name}({spec})"))];
    for field in spec.split(',') {
        let (ty, key) = field.split_once(' ').ok_or(BAD)?;
        let v = &a[key];
        words.push(match ty {
            "string" if key == "agentName" && v.is_null() => hash(""),
            "string" => hash(v.as_str().ok_or(BAD)?),
            "uint64" => number(v.as_u64().ok_or(BAD)?),
            "bool" => number(v.as_bool().ok_or(BAD)? as u64),
            "address" => bytes(v.as_str().filter(|s| address(s)).ok_or(BAD)?)?,
            "bytes32" => bytes(v.as_str().ok_or(BAD)?)?,
            "bytes" => hash(
                hex::decode(v.as_str().and_then(|s| s.strip_prefix("0x")).ok_or(BAD)?)
                    .map_err(|_| BAD)?,
            ),
            _ => return Err(BAD),
        })
    }
    Ok(typed("HyperliquidSignTransaction", chain, &words))
}
pub fn digest(
    a: &Value,
    net: Network,
    vault: Option<&str>,
    nonce: u64,
    expires: Option<u64>,
) -> Result<Word> {
    if is_user(a["type"].as_str().unwrap_or_default()) {
        if vault.is_some() || expires.is_some() {
            return Err("User-signed actions do not support vault or expiry");
        }
        user_digest(a, net, nonce, false)
    } else {
        Ok(agent_digest(action_hash(a, vault, nonce, expires)?, net))
    }
}
/// 原始对象仅用于签名摘要，字段顺序及数字文本不能经过 DTO 重排。
pub(super) fn verify(
    request: wire::ExchangeRequest,
    action: ExchangeAction,
    net: Network,
) -> Result<VerifiedAction> {
    let raw: Value = serde_json::from_str(request.action.get()).map_err(|_| BAD)?;
    let nonce = request.nonce.0;
    let expires = request.expires_after.map(|x| x.0);
    let vault_text = request.vault_address.map(|v| v.to_string());
    let vault = vault_text.as_deref();
    if expires.is_some_and(|e| e <= now()) {
        return Err("Action expired");
    }
    let mut cosigners = Vec::new();
    let (signer, action) = if let ExchangeAction::MultiSig(m) = action {
        let mut body = raw.clone();
        body.as_object_mut().ok_or(BAD)?.shift_remove("type");
        let h = action_hash(&body, vault, nonce, expires)?;
        let envelope = json!({"type":"multiSig","hyperliquidChain":chain_name(net),"signatureChainId":m.signature_chain_id,"nonce":nonce,"multiSigActionHash":format!("0x{}",hex::encode(h))});
        let outer = recover_typed(
            user_digest(&envelope, net, nonce, false)?,
            &request.signature,
        )?;
        let user = m.payload.multi_sig_user;
        if m.payload.outer_signer.to_string() != outer {
            return Err(BAD);
        }
        let action = &raw["payload"]["action"];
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
            user_digest(&inner, net, nonce, true)?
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
        (user, m.payload.action)
    } else {
        let hash = match action.signing_kind() {
            SigningKind::UserSigned => {
                if vault.is_some() || expires.is_some() {
                    return Err("User-signed actions do not support vault or expiry");
                }
                user_digest(&raw, net, nonce, false)?
            }
            SigningKind::L1 => agent_digest(action_hash(&raw, vault, nonce, expires)?, net),
            SigningKind::MultiSig => return Err(BAD),
        };
        (recover_typed(hash, &request.signature)?.parse()?, action)
    };
    Ok(VerifiedAction {
        signer,
        action: action.into_command()?,
        nonce: request.nonce,
        vault: request.vault_address,
        cosigners,
    })
}
