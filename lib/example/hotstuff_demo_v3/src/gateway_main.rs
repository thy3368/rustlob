#![allow(
    clippy::large_futures,
    reason = "与原启动器一致，nightly-2026-08-22 计算不透明 Future 布局时触发 ICE"
)]
use std::io::Write;
use std::sync::Arc;
mod api_server_v2;
mod cluster;
mod command_transport;
mod network;
mod storage;
mod validators;

use command_transport::{CommandTransport, SubmitError};
use hotstuff_demo_v3::{Command, CommittedExecution};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

use api_server_v2::{HotStuffBackend, Settings};
use example_veldra_api_gateway::{ExchangeV5, HttpGateway, InfoV3, WsV2};

fn main() -> Result<()> {
    let config = Settings::load()?;
    let transport = cluster::InProcessLeaderTransport::default();
    let replicas = cluster::start(network::StubNetwork, transport.clone())?;
    let backend = HotStuffBackend::new(transport, &replicas, &config)?;
    let exchange = Arc::clone(&backend.exchange);
    let info = Arc::clone(&backend.info);
    let gateway = HttpGateway::new()
        .mount(ExchangeV5::new(exchange))
        .mount(InfoV3::new(info))
        .mount(WsV2::new(backend.exchange, backend.info, backend.events));
    writeln!(
        std::io::stderr(),
        "HotStuff {:?} {} buyer={}",
        config.network,
        config.addr,
        config.buyer
    )?;
    tokio::runtime::Runtime::new()?.block_on(gateway.serve(config.addr))?;
    Ok(())
}
