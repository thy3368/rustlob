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
