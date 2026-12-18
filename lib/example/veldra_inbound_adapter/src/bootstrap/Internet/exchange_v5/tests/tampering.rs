use serde_json::{Value, json};

use super::*;

fn fixture(data: &str) -> Value {
    serde_json::from_str::<Value>(data.lines().next().unwrap()).unwrap()
}

#[test]
fn changed_fields_cannot_authorize_as_original_wallet() {
    for (data, path, value) in [
        (L1, "/action/orders/0/p", json!("1670.2")),
        (L1, "/nonce", json!(1)),
        (
            L1,
            "/vaultAddress",
            json!("0x1111111111111111111111111111111111111111"),
        ),
        (L1, "/expiresAfter", json!(100)),
        (USER, "/action/amount", json!("0")),
        (USER, "/action/signatureChainId", json!("0x1")),
    ] {
        let mut v = fixture(data);
        *v["request"].pointer_mut(path).unwrap() = value;
        let request = serde_json::from_value(v["request"].clone()).unwrap();
        let changed = recover_exchange_request(request, Network::Mainnet).unwrap();
        assert_ne!(hex::encode(changed.signer), v["signer"], "{path}");
    }
}
#[test]
fn cross_network_isolated() {
    for line in L1.lines().chain(USER.lines()) {
        let v: Vector = serde_json::from_str(line).unwrap();
        let other = if v.main {
            Network::Testnet
        } else {
            Network::Mainnet
        };
        match v.request.action.signing_scheme().unwrap() {
            SigningScheme::L1 => assert_ne!(
                hex::encode(recover_exchange_request(v.request, other).unwrap().signer),
                v.signer
            ),
            SigningScheme::UserSigned => assert!(matches!(
                recover_exchange_request(v.request, other),
                Err(ExchangeV5Error::InvalidPayload)
            )),
        }
    }
}
#[test]
fn invalid_scalars_and_recovery_ids() {
    let v: Vector = serde_json::from_str(L1.lines().next().unwrap()).unwrap();
    for bad in [
        "",
        "0x",
        "0x0",
        "1",
        "0xg",
        "0xffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
        "0x10000000000000000000000000000000000000000000000000000000000000000",
    ] {
        for r in [true, false] {
            let mut req = v.request.clone();
            if r {
                req.signature.r = bad.into()
            } else {
                req.signature.s = bad.into()
            }
            assert!(matches!(
                recover_exchange_request(req, Network::Mainnet),
                Err(ExchangeV5Error::InvalidSignature)
            ));
        }
    }
    for id in [0, 1, 26, 29, 255, u64::MAX] {
        let mut req = v.request.clone();
        req.signature.v = id;
        assert!(matches!(
            recover_exchange_request(req, Network::Mainnet),
            Err(ExchangeV5Error::InvalidSignature)
        ));
    }
    let mut req = v.request;
    req.signature.s = "0x8000000000000000000000000000000000000000000000000000000000000000".into();
    assert!(matches!(
        recover_exchange_request(req, Network::Mainnet),
        Err(ExchangeV5Error::InvalidSignature)
    ));
}
#[test]
fn invalid_envelope() {
    for (data, key, value) in [
        (L1, "nonce", json!(0)),
        (L1, "expiresAfter", json!(0)),
        (L1, "vaultAddress", json!("0x01")),
        (USER, "nonce", json!(1)),
        (USER, "expiresAfter", json!(1)),
        (
            USER,
            "vaultAddress",
            json!("0x1111111111111111111111111111111111111111"),
        ),
    ] {
        let mut v = fixture(data);
        v["request"][key] = value;
        let request = serde_json::from_value(v["request"].clone()).unwrap();
        assert!(recover_exchange_request(request, Network::Mainnet).is_err());
    }
}
