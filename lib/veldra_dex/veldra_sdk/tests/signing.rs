#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::needless_collect,
    clippy::indexing_slicing,
    reason = "测试需要断言、线程并发和构造测试签名"
)]

use std::collections::BTreeSet;
use std::sync::Arc;

use veldra_sdk::{
    ExchangeAction, ExchangeClient, LimitOrder, LocalSigner, Network, NonceProvider, OrderAction,
    OrderGrouping, OrderRequest, OrderType, Price, SharedNonce, Signer, Size, TimeInForce,
};

#[tokio::test]
async fn signs_typed_order_with_recoverable_signature() {
    let signer = LocalSigner::from_hex(&format!("0x{}", hex::encode([1_u8; 32])))
        .expect("known test key is valid");
    let address = signer.address();
    let client = ExchangeClient::builder()
        .signer(signer)
        .build()
        .expect("client config is valid");
    let action = ExchangeAction::Order(OrderAction {
        orders: vec![OrderRequest {
            asset: veldra_sdk::AssetId(0),
            is_buy: true,
            price: Price("62000".into()),
            size: Size("0.01".into()),
            reduce_only: false,
            order_type: OrderType::Limit(LimitOrder {
                tif: TimeInForce::Gtc,
            }),
            cloid: None,
        }],
        grouping: OrderGrouping::Na,
        builder: None,
    });
    let request = client
        .sign(action, Default::default())
        .await
        .expect("order signs");
    let action: serde_json::Value =
        serde_json::from_str(request.action.get()).expect("valid JSON action");
    let digest = veldra_sdk::protocol::signing::digest(
        &action,
        Network::Testnet,
        None,
        request.nonce.0,
        None,
    )
    .expect("protocol digest");
    assert_eq!(
        veldra_sdk::protocol::signing::recover(
            digest,
            &serde_json::to_value(request.signature).expect("signature serializes")
        )
        .expect("signature recovers"),
        address
    );
    assert_eq!(action["orders"][0]["p"], "62000");
}

#[tokio::test]
async fn signs_user_signed_multisig_participant_payload() {
    let signer = LocalSigner::from_hex(&format!("0x{}", hex::encode([1_u8; 32])))
        .expect("known test key is valid");
    let signer_address = signer.address();
    let client = ExchangeClient::builder()
        .signer(signer)
        .build()
        .expect("client config is valid");
    let user: veldra_sdk::Address = "0x1111111111111111111111111111111111111111"
        .parse()
        .expect("valid test address");
    let outer: veldra_sdk::Address = signer_address.parse().expect("signer address is valid");
    let action = ExchangeAction::CDeposit(veldra_sdk::UserSigned {
        signature_chain_id: veldra_sdk::SignatureChainId::default(),
        hyperliquid_chain: veldra_sdk::HyperliquidChain::Testnet,
        nonce: veldra_sdk::Nonce(0),
        command: veldra_sdk::CDepositAction {
            wei: veldra_sdk::Wei(10),
        },
    });
    let signature = client
        .sign_multi_sig_participant(
            action,
            user,
            outer,
            veldra_sdk::RequestOptions {
                nonce: Some(42),
                ..Default::default()
            },
        )
        .await
        .expect("participant payload signs");
    let signed_action = serde_json::json!({
        "type": "cDeposit",
        "signatureChainId": "0x66eee",
        "hyperliquidChain": "Testnet",
        "nonce": 42,
        "wei": 10,
        "payloadMultiSigUser": user,
        "outerSigner": outer,
    });
    let digest =
        veldra_sdk::protocol::signing::multi_sig_user_digest(&signed_action, Network::Testnet, 42)
            .expect("multisig user digest");
    assert_eq!(
        veldra_sdk::protocol::signing::recover(
            digest,
            &serde_json::to_value(signature).expect("signature serializes"),
        )
        .expect("participant signature recovers"),
        signer_address
    );
}

#[test]
fn shared_nonce_provider_has_no_duplicates() {
    let provider = Arc::new(SharedNonce::default());
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let provider = Arc::clone(&provider);
            std::thread::spawn(move || (0..100).map(|_| provider.next_nonce()).collect::<Vec<_>>())
        })
        .collect();
    let values: BTreeSet<_> = handles
        .into_iter()
        .flat_map(|h| h.join().expect("thread completes"))
        .collect();
    assert_eq!(values.len(), 800);
}
