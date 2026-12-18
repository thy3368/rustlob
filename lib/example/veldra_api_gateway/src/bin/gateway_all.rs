use example_veldra_api_gateway::*;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    tokio::runtime::Runtime::new()?.block_on(run())
}
async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::from_env()?;
    let backend = OfflineBackend::load(&config)?;
    HttpGateway::new()
        .mount(ExchangeV5::new(backend.exchange()))
        .mount(InfoV3::new(backend.info()))
        .mount(WsV2::new(
            backend.exchange(),
            backend.info(),
            backend.events(),
        ))
        .serve(config.addr)
        .await?;
    Ok(())
}
