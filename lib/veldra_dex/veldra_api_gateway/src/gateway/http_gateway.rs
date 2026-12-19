#![expect(
    clippy::disallowed_macros,
    reason = "离线协议层使用 JSON 编解码、Tokio 宏与同步内存状态，未进入撮合热路径"
)]
use std::io;
use std::net::SocketAddr;

use axum::Router;

use super::Endpoint;
#[derive(Default)]
pub struct HttpGateway {
    router: Router,
}
impl HttpGateway {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn mount(self, e: impl Endpoint) -> Self {
        Self {
            router: self.router.merge(e.routes()),
        }
    }
    pub fn into_router(self) -> Router {
        self.router
    }
    pub async fn serve(self, addr: SocketAddr) -> io::Result<()> {
        let listener = tokio::net::TcpListener::bind(addr).await?;
        axum::serve(
            listener,
            self.router
                .into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(shutdown())
        .await
    }
}
async fn shutdown() {
    #[cfg(unix)]
    if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        tokio::select! {_=term.recv()=>{},_=tokio::signal::ctrl_c()=>{}}
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}
