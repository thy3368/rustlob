use std::net::SocketAddr;

use axum::Router;
use axum::extract::{ConnectInfo, State, WebSocketUpgrade};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;

use super::subscription::Connection;
use super::{WsV2, session};
impl crate::Endpoint for WsV2 {
    fn routes(self) -> Router {
        Router::new().route("/ws", get(upgrade)).with_state(self)
    }
}
async fn upgrade(
    State(ws): State<WsV2>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    socket: WebSocketUpgrade,
) -> Response {
    let Some(conn) = Connection::open(ws, addr.ip()) else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    socket
        .max_message_size(1 << 20)
        .max_frame_size(1 << 20)
        .on_upgrade(move |socket| session::run(socket, conn))
}
