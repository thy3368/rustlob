use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
pub fn reject(message: &'static str) -> Response {
    (StatusCode::UNPROCESSABLE_ENTITY, message).into_response()
}
