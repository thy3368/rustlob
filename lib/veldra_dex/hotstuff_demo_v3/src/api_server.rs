use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};

use crate::{Command, CommandTransport, SubmitError};

pub fn router<T: CommandTransport>(transport: T, limit: Duration) -> Router {
    Router::new()
        .route("/commands", post(submit::<T>))
        .with_state((transport, limit))
}

async fn submit<T: CommandTransport>(
    State((transport, limit)): State<(T, Duration)>,
    Json(command): Json<Command>,
) -> Result<impl axum::response::IntoResponse, (StatusCode, &'static str)> {
    match tokio::time::timeout(limit, transport.submit_and_wait_commit(command)).await {
        Ok(Ok(receipt)) => Ok((
            [(axum::http::header::CONTENT_TYPE, "application/json")],
            receipt.into_bytes(),
        )),
        Ok(Err(SubmitError::InvalidId)) => Err((StatusCode::BAD_REQUEST, "request_id 不能为空")),
        Ok(Err(SubmitError::Duplicate)) => Err((StatusCode::CONFLICT, "request_id 已使用")),
        Ok(Err(SubmitError::InvalidReceipt)) => {
            Err((StatusCode::INTERNAL_SERVER_ERROR, "已提交回执解码失败"))
        }
        Ok(Err(SubmitError::Unavailable)) => {
            Err((StatusCode::SERVICE_UNAVAILABLE, "提交服务不可用"))
        }
        Err(_) => Err((StatusCode::GATEWAY_TIMEOUT, "等待提交超时，命令仍可能执行")),
    }
}
