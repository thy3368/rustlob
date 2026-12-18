use serde_json::{Value, json};

use super::*;

#[test]
fn blackbox_sdk_requests() {
    let input: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tests/exchange_v5/fixtures/blackbox.json"
    )))
    .unwrap();
    assert_eq!(Network::default(), Network::Testnet);
    for item in input["requests"].as_array().unwrap() {
        let recovered = recover_exchange_request(
            serde_json::from_value(item.clone()).unwrap(),
            Network::Testnet,
        )
        .unwrap();
        assert_eq!(hex::encode(recovered.signer), input["signer"]);
    }
}
#[test]
fn unsupported_actions_are_explicit() {
    for name in
        serde_json::from_str::<Vec<String>>(include_str!("fixtures/unsupported.json")).unwrap()
    {
        let action: ExchangeActionV5 = serde_json::from_value(json!({"type":name})).unwrap();
        assert!(
            matches!(action.signing_scheme(),Err(ExchangeV5Error::UnsupportedActionType(s)) if s==name)
        );
    }
}
#[test]
fn mock_statuses_without_crypto() {
    for (i, kind, count) in [
        (0, "order", 1),
        (1, "order", 2),
        (2, "cancel", 1),
        (3, "cancel", 1),
        (4, "order", 1),
    ] {
        let v: Vector = serde_json::from_str(L1.lines().nth(i).unwrap()).unwrap();
        let response = serde_json::to_value(translator::mock_response(&v.request.action)).unwrap();
        assert_eq!(response["response"]["type"], kind);
        assert_eq!(
            response["response"]["data"]["statuses"]
                .as_array()
                .unwrap()
                .len(),
            count
        );
    }
}
#[actix_web::test]
async fn http_checks_signature_before_mock() {
    use actix_web::{App, test};
    let app =
        test::init_service(App::new().service(build_exchange_v5_scope(Network::Mainnet))).await;
    let mut body =
        serde_json::from_str::<Value>(L1.lines().next().unwrap()).unwrap()["request"].clone();
    for (v, status) in [(body["signature"]["v"].clone(), 200), (json!(29), 400)] {
        body["signature"]["v"] = v;
        let req = test::TestRequest::post()
            .uri("/exchange-v5")
            .set_json(&body)
            .to_request();
        let response = test::call_service(&app, req).await;
        assert_eq!(response.status().as_u16(), status);
        let result: Value = test::read_body_json(response).await;
        assert_eq!(result["status"], if status == 200 { "ok" } else { "err" });
    }
}
