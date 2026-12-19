#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::indexing_slicing,
    reason = "签名测试使用固定 JSON 样本与断言"
)]

use serde_json::{Value, json};
use veldra_exchange_protocol::signing::{
    action_hash, digest, multi_sig_user_digest, recover, recover_typed,
};
use veldra_exchange_protocol::{
    ExchangeAction, Network, RecoveryId, Signature, SignatureChainId, SubAccount,
};

const USER: &str = "0x1111111111111111111111111111111111111111";

#[test]
fn typed_and_json_signatures_recover_python_sdk_signers() {
    let vectors: Vec<Value> = serde_json::from_str(include_str!(
        "../../veldra_api_gateway/fixtures/exchange/sdk.json"
    ))
    .unwrap();
    for v in vectors {
        let network = if v["main"] == true {
            Network::Mainnet
        } else {
            Network::Testnet
        };
        let hash = digest(
            &v["action"],
            network,
            v["vaultAddress"].as_str(),
            v["nonce"].as_u64().unwrap(),
            v["expiresAfter"].as_u64(),
        )
        .unwrap();
        assert_eq!(hex::encode(hash), v["digest"]);
        let signature: Signature = serde_json::from_value(v["signature"].clone()).unwrap();
        assert_eq!(recover_typed(hash, &signature).unwrap(), v["signer"]);
        assert_eq!(recover(hash, &v["signature"]).unwrap(), v["signer"]);
    }
    for (id, parity) in [(0, 0), (1, 1), (27, 0), (28, 1)] {
        assert_eq!(RecoveryId::try_from(id).unwrap().parity(), parity);
    }
    assert!(RecoveryId::try_from(2).is_err());
    assert!(SignatureChainId::try_from(String::from("1")).is_err());
    assert_eq!(
        String::from(SubAccount::try_from(USER.to_owned()).unwrap()),
        USER
    );
}

#[test]
fn user_actions_require_matching_network_and_nonce_and_forbid_l1_options() {
    for kind in [
        "usdSend",
        "withdraw3",
        "spotSend",
        "usdClassTransfer",
        "sendAsset",
        "sendToEvmWithData",
        "approveAgent",
        "approveBuilderFee",
        "tokenDelegate",
        "cDeposit",
        "cWithdraw",
        "userDexAbstraction",
        "userSetAbstraction",
        "convertToMultiSigUser",
        "multiSig",
    ] {
        let action = json!({"type":kind,"hyperliquidChain":"Testnet","nonce":1});
        for (vault, expiry) in [(Some(USER), None), (None, Some(10))] {
            assert_eq!(
                digest(&action, Network::Testnet, vault, 1, expiry),
                Err("User-signed actions do not support vault or expiry"),
                "{kind}"
            );
        }
        assert_eq!(
            digest(&action, Network::Mainnet, None, 1, None),
            Err("Invalid chain or nonce")
        );
        assert_eq!(
            digest(&action, Network::Testnet, None, 2, None),
            Err("Invalid chain or nonce")
        );
    }
}

#[test]
fn typed_fields_preserve_payload_and_address_boundaries() {
    let sign = |a: &Value| digest(a, Network::Testnet, None, 1, None);
    let mut agent = json!({"type":"approveAgent","hyperliquidChain":"Testnet",
        "signatureChainId":"0x1","nonce":1,"agentAddress":USER,"agentName":null});
    let unnamed = sign(&agent).unwrap();
    agent["agentName"] = json!("");
    assert_eq!(sign(&agent), Ok(unnamed));
    agent["agentName"] = json!("demo");
    assert_ne!(sign(&agent).unwrap(), unnamed);
    agent["payloadMultiSigUser"] = json!(USER);
    agent["outerSigner"] = json!(USER);
    let multi = multi_sig_user_digest(&agent, Network::Testnet, 1).unwrap();
    assert_ne!(multi, [0; 32]);
    assert_ne!(multi, sign(&agent).unwrap());
    // 42 字节但前缀不是 ASCII，拒绝时不能在字符中间切片。
    let unicode_address = format!("错{}", "1".repeat(39));
    for invalid in [
        unicode_address.as_str(),
        "0x11",
        "111111111111111111111111111111111111111111",
        "0x111111111111111111111111111111111111111z",
    ] {
        agent["agentAddress"] = json!(invalid);
        assert!(sign(&agent).is_err());
        assert!(action_hash(&agent, Some(invalid), 1, None).is_err());
    }
    let mut envelope = json!({"type":"multiSig","hyperliquidChain":"Testnet",
        "signatureChainId":"0x1","nonce":1,"multiSigActionHash":format!("0x{}", "ab".repeat(32))});
    assert!(sign(&envelope).is_ok());
    envelope["multiSigActionHash"] = json!("0x");
    assert!(sign(&envelope).is_err());
    let mut transfer = json!({"type":"usdClassTransfer","hyperliquidChain":"Testnet",
        "signatureChainId":"0x1","nonce":1,"amount":"1","toPerp":false});
    let from_perp = sign(&transfer).unwrap();
    transfer["toPerp"] = json!(true);
    assert_ne!(sign(&transfer).unwrap(), from_perp);
    let evm = json!({"type":"sendToEvmWithData","hyperliquidChain":"Testnet",
        "signatureChainId":"0x1","nonce":1,"token":"USDC","amount":"1","sourceDex":"",
        "destinationRecipient":USER,"addressEncoding":"hex","destinationChainId":1,
        "gasLimit":21000,"data":"0x1234"});
    assert!(sign(&evm).is_ok());
}

#[test]
fn validate_batches_and_multisig_before_execution() {
    let valid = |v| {
        serde_json::from_value::<ExchangeAction>(v)
            .unwrap()
            .validate()
            .is_ok()
    };
    for empty in [
        json!({"type":"order","orders":[],"grouping":"na"}),
        json!({"type":"cancel","cancels":[]}),
        json!({"type":"cancelByCloid","cancels":[]}),
        json!({"type":"batchModify","modifies":[]}),
    ] {
        assert!(!valid(empty));
    }
    let wrap = |action: Value, count| {
        json!({"type":"multiSig","signatureChainId":"0x1",
        "signatures":vec![json!({"r":"0x1","s":"0x1","v":27});count],
        "payload":{"multiSigUser":USER,"outerSigner":USER,"action":action}})
    };
    let noop = json!({"type":"noop"});
    for count in [0, 1, 16, 17] {
        assert_eq!(valid(wrap(noop.clone(), count)), (1..=16).contains(&count));
    }
    assert!(!valid(wrap(wrap(noop, 1), 1)));
    assert!(!valid(wrap(json!({"type":"cancel","cancels":[]}), 1)));
}
