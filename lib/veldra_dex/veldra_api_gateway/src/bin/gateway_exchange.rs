use example_veldra_api_gateway::*;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    tokio::runtime::Runtime::new()?.block_on(run())
}
async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::from_env()?;
    let exchange = OfflineExchange::load(&config)?;
    HttpGateway::new()
        .mount(ExchangeV5::new(exchange))
        .serve(config.addr)
        .await?;
    Ok(())
}
