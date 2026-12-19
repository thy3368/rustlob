#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::print_stdout,
    reason = "示例读取运行参数并输出行情事件"
)]

use veldra_sdk::{WsClient, WsSubscription};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = WsClient::builder()
        .base_url(std::env::var("VELDRA_WS_URL").unwrap_or_else(|_| "ws://127.0.0.1:8080".into()))
        .connect()
        .await?;
    client
        .subscribe(WsSubscription::Trades { coin: "BTC".into() })
        .await?;
    loop {
        let event = client.next_event().await?;
        println!("{event:?}");
    }
}
