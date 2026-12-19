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
    match service.handle_bytes(&body) {
        Ok(value) => Json(value).into_response(),
        Err(error) => super::error::reject(error),
    }
}
