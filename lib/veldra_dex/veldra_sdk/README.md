# Veldra Exchange Rust SDK

异步 Rust 客户端通过共享 Exchange 协议类型构造、签名并提交请求。

```rust,no_run
use veldra_sdk::{ExchangeClient, LocalSigner, Network};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let key = std::env::var("VELDRA_PRIVATE_KEY")?;
    let client = ExchangeClient::builder()
        .base_url("http://127.0.0.1:8080")
        .network(Network::Testnet)
        .signer(LocalSigner::from_hex(&key)?)
        .build()?;
    let _ = client.noop(veldra_sdk::NoopAction {}).await?;
    Ok(())
}
```

默认提交到 `/exchange`。使用 `path("/exchange-v5")` 可配置兼容路由。
强类型 Action 和结果定义从 `veldra_sdk` 根模块导出。

`sign` 返回可离线检查的协议请求，`submit_signed` 提交已有签名请求。
`execute` 组合签名和提交。可使用 `with_options` 设置一次请求的 nonce、
vault 地址和过期时间，再调用 `execute`。

## WebSocket 客户端

`WsClient` 管理单条 WebSocket 连接、请求匹配和事件接收。断线后的重连及订阅恢复由调用方负责。

```rust,no_run
use veldra_sdk::{WsClient, WsSubscription};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = WsClient::builder()
        .base_url("ws://127.0.0.1:8080")
        .path("/ws")
        .connect()
        .await?;
    client.subscribe(WsSubscription::Trades { coin: "BTC".into() }).await?;
    let event = client.next_event().await?;
    println!("{event:?}");
    client.close().await?;
    Ok(())
}
```

支持网关定义的 28 种订阅。可用 `post_info` 查询 Info，或先通过 `ExchangeClient::sign` 生成签名请求，再交给 `post_action`。默认每 30 秒发送心跳，事件缓冲区容量默认为 128。
