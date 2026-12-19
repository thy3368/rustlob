#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::print_stdout,
    reason = "示例读取运行参数和私钥并展示返回结果"
)]

use veldra_sdk::{ExchangeAction, ExchangeClient, InfoRequest, LocalSigner, Network, WsClient};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ws = WsClient::builder()
        .base_url(std::env::var("VELDRA_WS_URL").unwrap_or_else(|_| "ws://127.0.0.1:8080".into()))
        .connect()
        .await?;
    let info = ws.post_info(InfoRequest::AllMids { dex: None }).await?;
    println!("all mids: {}", std::any::type_name_of_val(&info));

    let signer = LocalSigner::from_hex(&std::env::var("VELDRA_PRIVATE_KEY")?)?;
    let exchange = ExchangeClient::builder()
        .base_url(
            std::env::var("VELDRA_HTTP_URL").unwrap_or_else(|_| "http://127.0.0.1:8080".into()),
        )
        .network(Network::Testnet)
        .signer(signer)
        .build()?;
    let signed = exchange
        .sign(
            ExchangeAction::Noop(veldra_sdk::NoopAction {}),
            Default::default(),
        )
        .await?;
    let result = ws.post_action(signed).await?;
    println!("action result: {result:?}");
    ws.close().await?;
    Ok(())
}
