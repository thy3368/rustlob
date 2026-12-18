#![expect(
    clippy::disallowed_methods,
    reason = "离线协议层使用 JSON 编解码、Tokio 宏与同步内存状态，未进入撮合热路径"
)]
use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};

use super::ExchangeV5;
impl crate::Endpoint for ExchangeV5 {
    fn routes(self) -> Router {
        Router::new()
            .route("/exchange", post(handle))
            .route("/exchange-v5", post(handle))
            .with_state(self)
    }
}
async fn handle(State(service): State<ExchangeV5>, body: Bytes) -> Response {
    match serde_json::from_slice(&body)
        .map_err(|_| crate::endpoint::INVALID)
        .and_then(|v| service.handle(&v))
    {
        Ok(v) => Json(v).into_response(),
        Err(e) => super::error::reject(e),
    }
}
