#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "测试断言"
)]
use axum::body::Body;
use axum::http::Request;
use example_veldra_api_gateway::*;
use tower::ServiceExt;
#[tokio::test]
async fn isolated_routes() {
    let backend = OfflineBackend::load(&Config::default()).unwrap();
    for all in [true, false] {
        let mut gateway = HttpGateway::new().mount(ExchangeV5::new(backend.exchange()));
        if all {
            gateway = gateway.mount(InfoV3::new(backend.info())).mount(WsV2::new(
                backend.exchange(),
                backend.info(),
                backend.events(),
            ))
        }
        let router = gateway.into_router();
        for path in ["/exchange", "/exchange-v5", "/info", "/info-v3", "/ws"] {
            let req = Request::post(path)
                .body(Body::from(r#"{"type":"meta"}"#))
                .unwrap();
            let status = router.clone().oneshot(req).await.unwrap().status();
            assert_eq!(
                status,
                if path.starts_with("/exchange") {
                    422
                } else if !all {
                    404
                } else if path == "/ws" {
                    405
                } else {
                    200
                }
            );
        }
    }
}
