use actix_web::{App, test};
use serde_json::Value;

#[actix_web::test]
async fn official_vectors_on_both_routes() {
    let app = test::init_service(App::new().configure(super::super::configure)).await;
    let requests: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tests/info_v3/requests.json"
    )))
    .unwrap();
    let mut cases = serde_json::Map::new();
    for group in ["common", "perpetuals", "spot", "errors"] {
        let path = format!(
            "{}/../../../tests/info_v3/fixtures/{group}/mainnet.json",
            env!("CARGO_MANIFEST_DIR")
        );
        cases.extend(
            serde_json::from_str::<serde_json::Map<String, Value>>(
                &std::fs::read_to_string(path).unwrap(),
            )
            .unwrap(),
        );
    }
    assert_eq!(cases.len(), requests.as_object().unwrap().len());
    for route in ["/info", "/info-v3"] {
        for (key, request) in requests.as_object().unwrap() {
            let req = test::TestRequest::post()
                .uri(route)
                .set_json(request)
                .to_request();
            let response = test::call_service(&app, req).await;
            let expected = &cases[key];
            assert_eq!(
                response.status().as_u16(),
                expected["status"].as_u64().unwrap() as u16,
                "{key}"
            );
            if response.status().as_u16() == 500 {
                assert_eq!(
                    response.headers().get("content-type").unwrap(),
                    "application/json"
                );
            }
            let body = test::read_body(response).await;
            let actual = serde_json::from_slice::<Value>(&body)
                .unwrap_or_else(|_| Value::String(String::from_utf8(body.to_vec()).unwrap()));
            if let Some(value) = expected.get("body") {
                assert_eq!(&actual, value, "{key}");
            } else {
                assert!(actual.is_object() || actual.is_array(), "{key}");
            }
        }
    }
}
