#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "测试向量与断言"
)]
use std::sync::{Arc, mpsc};

use example_veldra_api_gateway::application::{
    Address, ExchangeAction, ExchangeExecutor, ExchangeResult, Nonce, SigningContext, now,
};
use example_veldra_api_gateway::endpoint::exchange_v5::signing::*;
use example_veldra_api_gateway::{ExchangeV5, *};
use k256::ecdsa::SigningKey;
use serde_json::{Value, json};
#[test]
fn python_sdk_vectors() {
    let rows: Vec<Value> =
        serde_json::from_str(include_str!("../fixtures/exchange/sdk.json")).unwrap();
    assert_eq!(rows.len(), 6);
    for v in rows {
        let a = &v["action"];
        let net = if v["main"] == true {
            Network::Mainnet
        } else {
            Network::Testnet
        };
        let vault = v["vaultAddress"].as_str();
        let n = v["nonce"].as_u64().unwrap();
        let expiry = v["expiresAfter"].as_u64();
        if !v["msgpack"].is_null() {
            assert_eq!(hex::encode(message_pack(a).unwrap()), v["msgpack"]);
            assert_eq!(
                hex::encode(action_hash(a, vault, n, expiry).unwrap()),
                v["actionHash"]
            )
        }
        let h = digest(a, net, vault, n, expiry).unwrap();
        assert_eq!(hex::encode(h), v["digest"]);
        assert_eq!(recover(h, &v["signature"]).unwrap(), v["signer"]);
    }
}
fn signed(a: Value, n: u64) -> Value {
    let signature = sign_hash(digest(&a, Network::Testnet, None, n, None).unwrap());
    json!({"action":a,"nonce":n,"signature":signature})
}
fn sign_hash(hash: [u8; 32]) -> Value {
    let key = SigningKey::from_slice(&[1; 32]).unwrap();
    let (sig, id) = key.sign_prehash_recoverable(&hash).unwrap();
    json!({"r":format!("0x{}",hex::encode(sig.r().to_bytes())),"s":format!("0x{}",hex::encode(sig.s().to_bytes())),"v":id.to_byte()+27})
}
const USER: &str = "0x1a642f0e3c3af545e7acbd38b07251b3990914f1";
fn send(exchange: &ExchangeV5, value: &Value) -> Value {
    let bytes = serde_json::to_vec(value).unwrap();
    exchange.handle_bytes(&bytes).unwrap()
}

fn backend() -> OfflineBackend {
    OfflineBackend::load(&Config {
        accounts: vec![USER.into()],
        ..Config::default()
    })
    .unwrap()
}
#[test]
fn batch_partial_modify_and_replay() {
    let b = backend();
    let ex = ExchangeV5::new(b.exchange());
    let info = InfoV3::new(b.info());
    let n = now();
    let o = json!({"a":0,"b":true,"p":"62000","s":"1","r":false,"t":{"limit":{"tif":"Gtc"}}});
    let mut invalid = o.clone();
    invalid["s"] = json!("-1");
    let mut fill = o.clone();
    fill["p"] = json!("66000");
    let packet = signed(
        json!({"type":"order","orders":[o,invalid,fill],"grouping":"na"}),
        n,
    );
    let response = send(&ex, &packet);
    let rows = &response["response"]["data"]["statuses"];
    assert_eq!(rows[0]["resting"]["oid"], 1);
    assert!(rows[1]["error"].is_string());
    assert_eq!(rows[2]["filled"]["avgPx"], "65001");
    assert_eq!(send(&ex, &packet)["status"], "err");
    let response = send(
        &ex,
        &signed(json!({"type":"modify","oid":1,"order":o}), n + 1),
    );
    assert!(response["response"]["data"]["statuses"][0]["resting"].is_object());
    assert_eq!(
        info.handle(&json!({"type":"orderStatus","user":USER,"oid":1}))
            .unwrap()["order"]["status"],
        "canceled"
    );
    assert_eq!(
        info.handle(&json!({"type":"userFillsByTime","user":USER,"startTime":n+60000}))
            .unwrap(),
        json!([])
    );
    let mut corrupt = packet.clone();
    corrupt["nonce"] = json!(n + 2);
    assert_eq!(send(&ex, &corrupt)["status"], "err");
}
#[test]
fn nonce_window_and_twap() {
    let ex = ExchangeV5::new(backend().exchange());
    let n = now();
    let a = json!({"type":"twapOrder","twap":{"a":0,"b":true,"s":"1","r":false,"m":5,"t":true}});
    let result = send(&ex, &signed(a, n));
    assert_eq!(result["response"]["data"]["status"]["running"]["twapId"], 1);
    let cancel = json!({"type":"twapCancel","a":0,"t":1});
    assert_eq!(
        send(&ex, &signed(cancel.clone(), n + 2))["response"]["data"]["status"],
        "success"
    );
    assert!(send(&ex, &signed(cancel, n + 1))["response"]["data"]["status"]["error"].is_string());
    for t in [n - 172800000, n + 86410000] {
        assert_eq!(
            send(&ex, &signed(json!({"type":"noop"}), t))["status"],
            "err"
        )
    }
}

type Call = (ExchangeAction, SigningContext, Nonce, Option<Address>);
struct Recorder(mpsc::Sender<Call>);
impl ExchangeExecutor for Recorder {
    fn network(&self) -> Network {
        Network::Testnet
    }
    fn execute(
        &self,
        action: ExchangeAction,
        signing: SigningContext,
        nonce: Nonce,
        vault: Option<Address>,
    ) -> Result<ExchangeResult, &'static str> {
        self.0.send((action, signing, nonce, vault)).unwrap();
        Ok(ExchangeResult::Default)
    }
}
fn recording_exchange() -> (ExchangeV5, mpsc::Receiver<Call>) {
    let (tx, rx) = mpsc::channel();
    (ExchangeV5::new(Arc::new(Recorder(tx))), rx)
}

#[test]
fn executor_receives_signed_action_and_original_decimal_text() {
    let (ex, calls) = recording_exchange();
    let n = now();
    for action in [
        json!({"type":"order","grouping":"na","orders":[{"p":"01.2300","a":0,"b":true,"s":"1","r":false,"t":{"limit":{"tif":"Gtc"}}}]}),
        json!({"type":"cancel","cancels":[{"a":0,"o":7}]}),
        json!({"type":"usdSend","hyperliquidChain":"Testnet","signatureChainId":"0x66eee","destination":USER,"amount":"2","time":n}),
    ] {
        let packet = signed(action.clone(), n);
        assert_eq!(send(&ex, &packet)["status"], "ok");
        let (received, signing, nonce, vault) = calls.try_recv().unwrap();
        assert_eq!(signing.signer.to_string(), USER);
        assert!(signing.cosigners.is_empty());
        assert_eq!((nonce, vault), (Nonce(n), None));
        assert_eq!(serde_json::to_value(received).unwrap(), action);
    }
    assert!(calls.try_recv().is_err());
}

const MULTI: &str = "0x1111111111111111111111111111111111111111";
fn multisig(inner: Value, n: u64, count: usize) -> Value {
    let signature = signed(json!([MULTI, USER, inner]), n)["signature"].clone();
    multisig_request(inner, n, vec![signature; count], None)
}

fn multisig_request(inner: Value, n: u64, signatures: Vec<Value>, vault: Option<&str>) -> Value {
    let payload = json!({"multiSigUser":MULTI, "outerSigner":USER, "action":inner});
    let mut action =
        json!({"signatureChainId":"0x66eee","signatures":signatures,"payload":payload});
    let hash = action_hash(&action, vault, n, None).unwrap();
    let mut request = signed(
        json!({"type":"multiSig","hyperliquidChain":"Testnet","signatureChainId":"0x66eee","nonce":n,"multiSigActionHash":format!("0x{}",hex::encode(hash))}),
        n,
    );
    request["vaultAddress"] = json!(vault);
    action["type"] = json!("multiSig");
    request["action"] = action;
    request
}

#[test]
fn multisig_executes_only_inner_action_with_recovered_identities() {
    let (ex, calls) = recording_exchange();
    let n = now();
    let inner = json!({"type":"cancel","cancels":[{"a":0,"o":9}]});
    let request = multisig(inner.clone(), n, 1);
    assert_eq!(send(&ex, &request)["status"], "ok");
    let (action, signing, nonce, vault) = calls.try_recv().unwrap();
    assert_eq!(serde_json::to_value(action).unwrap(), inner);
    assert_eq!(signing.signer.to_string(), MULTI);
    assert_eq!(signing.cosigners, vec![USER.parse::<Address>().unwrap()]);
    assert_eq!((nonce, vault), (Nonce(n), None));
    assert!(calls.try_recv().is_err());
}

#[test]
fn invalid_requests_never_reach_executor() {
    let (ex, calls) = recording_exchange();
    let n = now();
    let inner = json!({"type":"noop"});
    let nested = multisig(inner.clone(), n, 1);
    for action in [
        json!({"type":"unknown"}),
        json!({"type":"cancel","cancels":[]}),
    ] {
        assert!(
            ex.handle_bytes(&serde_json::to_vec(&signed(action, n)).unwrap())
                .is_err()
        );
    }
    let packet = multisig(nested["action"].clone(), n, 1);
    assert!(
        ex.handle_bytes(&serde_json::to_vec(&packet).unwrap())
            .is_err()
    );
    let mut expired = signed(inner.clone(), n);
    expired["expiresAfter"] = json!(n - 1);
    let mut invalid = signed(inner.clone(), n);
    invalid["signature"]["r"] = json!("0x0");
    for (packet, error) in [
        (expired, "Action expired"),
        (invalid, "Invalid signature"),
        (multisig(inner, n, 2), "Invalid signature"),
    ] {
        assert_eq!(send(&ex, &packet), json!({"status":"err","response":error}));
    }
    assert!(calls.try_recv().is_err());
}

#[test]
fn vault_is_part_of_l1_digest_and_rejected_for_user_signatures() {
    let (ex, calls) = recording_exchange();
    let n = now();
    let action = json!({"type":"noop"});
    let signature = sign_hash(digest(&action, Network::Testnet, Some(MULTI), n, None).unwrap());
    let packet = json!({"action":action,"nonce":n,"vaultAddress":MULTI,"signature":signature});
    assert_eq!(send(&ex, &packet)["status"], "ok");
    let (_, signing, nonce, vault) = calls.try_recv().unwrap();
    assert_eq!(signing.signer.to_string(), USER);
    assert_eq!((nonce, vault), (Nonce(n), Some(MULTI.parse().unwrap())));

    let mut user = signed(
        json!({"type":"cDeposit","hyperliquidChain":"Testnet","signatureChainId":"0x66eee","wei":1,"nonce":n}),
        n,
    );
    user["vaultAddress"] = json!(MULTI);
    assert_eq!(
        send(&ex, &user),
        json!({"status":"err","response":"User-signed actions do not support vault or expiry"})
    );
    assert!(calls.try_recv().is_err());
}

#[test]
fn user_signed_multisig_checks_inner_digest_and_rejects_vault() {
    let (ex, calls) = recording_exchange();
    let inner = json!({"type":"usdSend","destination":USER,"time":7,"amount":"1","signatureChainId":"0x66eee","hyperliquidChain":"Testnet"});
    // 来自 Python SDK 的 sign_multi_sig_user_signed_action_payload 测试向量。
    let signature = json!({
        "r":"0x39645a56a5d42659958883d07681b30f784a2d03b7ba672b954e7bc08ed5ef2",
        "s":"0x36abfcf0d1d57e531513de7c764d7d7fef6fa9d40d81f2bc673fe61de8a38db9",
        "v":27
    });
    let request = multisig_request(inner.clone(), 7, vec![signature.clone()], None);
    assert_eq!(send(&ex, &request)["status"], "ok");
    let (action, signing, _, _) = calls.try_recv().unwrap();
    assert_eq!(serde_json::to_value(action).unwrap(), inner);
    assert_eq!(
        signing.cosigners,
        ["0x5050a4f4b3f9338c3472dcc01a87c76a144b3c9c"
            .parse::<Address>()
            .unwrap()]
    );
    let request = multisig_request(inner, 7, vec![signature], Some(USER));
    assert_eq!(
        send(&ex, &request),
        json!({"status":"err","response":"Invalid signature"})
    );
    assert!(calls.try_recv().is_err());
}

#[test]
fn signatures_are_bound_to_the_network() {
    let (ex, calls) = recording_exchange();
    let n = now();
    let action = json!({"type":"noop"});
    let id = action_hash(&action, None, n, None).unwrap();
    let signature = sign_hash(agent_digest(id, Network::Mainnet));
    assert_ne!(
        recover(agent_digest(id, Network::Testnet), &signature).unwrap(),
        USER
    );

    let transfer = json!({"type":"usdSend","destination":USER,"time":n,"amount":"1",
        "signatureChainId":"0x66eee","hyperliquidChain":"Mainnet"});
    let signature = sign_hash(digest(&transfer, Network::Mainnet, None, n, None).unwrap());
    let request = json!({"action":transfer,"signature":signature,"nonce":n});
    assert_eq!(
        send(&ex, &request),
        json!({"status":"err","response":"Invalid chain or nonce"})
    );
    assert!(calls.try_recv().is_err());
}
