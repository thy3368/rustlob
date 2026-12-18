#![allow(
    clippy::large_futures,
    reason = "nightly-2026-08-22 计算不透明 Future 布局时触发 ICE"
)]

mod api_server;
mod cluster;
mod network;
mod storage;
mod validators;

use std::io::Write;
use std::time::Duration;

use hotstuff_demo_v3::{Command, CommittedReceipt, DEFAULT_ADDR};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> Result<()> {
    let transport = cluster::InProcessLeaderTransport::default();
    let _replicas = cluster::start(network::StubNetwork, transport.clone())?;
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(run(transport))
}

async fn run(transport: impl CommandTransport) -> Result<()> {
    let listener = tokio::net::TcpListener::bind(DEFAULT_ADDR).await?;
    let router = api_server::router(transport, Duration::from_secs(15));
    writeln!(
        std::io::stderr(),
        "服务已启动 http://{DEFAULT_ADDR}/commands，按 Ctrl+C 停止"
    )?;
    axum::serve(listener, router).await?;
    Ok(())
}

#[derive(Debug)]
enum SubmitError {
    InvalidId,
    Duplicate,
    Unavailable,
    InvalidReceipt,
}

trait CommandTransport: Clone + Send + Sync + 'static {
    fn submit_and_wait_commit(
        &self,
        command: Command,
    ) -> impl std::future::Future<Output = std::result::Result<CommittedReceipt, SubmitError>> + Send;
}

#[cfg(test)]
mod tests;
