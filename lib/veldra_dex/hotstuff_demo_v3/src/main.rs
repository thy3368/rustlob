#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::disallowed_macros,
        clippy::disallowed_methods,
        clippy::indexing_slicing
    )
)]

use std::io::Write;
use std::sync::Arc;

mod api_server;
mod cluster;
mod network;
mod storage;
#[cfg(test)]
mod test_support;
mod validators;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

use api_server::{HotStuffBackend, Settings};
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
