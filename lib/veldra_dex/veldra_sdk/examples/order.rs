#![allow(
    clippy::disallowed_methods,
    reason = "示例通过环境变量读取用户配置，并用问号传播应用入口错误"
)]

use veldra_sdk::{
    ExchangeAction, ExchangeClient, LimitOrder, LocalSigner, Network, OrderAction, OrderGrouping,
    OrderRequest, OrderType, Price, Size, TimeInForce,
};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let key = std::env::var("VELDRA_PRIVATE_KEY")?;
    let client = ExchangeClient::builder()
        .base_url(std::env::var("VELDRA_BASE_URL")?)
        .network(Network::Testnet)
        .signer(LocalSigner::from_hex(&key)?)
        .build()?;
    let result = client
        .execute(
            ExchangeAction::Order(OrderAction {
                orders: vec![OrderRequest {
                    asset: veldra_sdk::AssetId(0),
                    is_buy: true,
                    price: Price("62000".into()),
                    size: Size("0.01".into()),
                    reduce_only: false,
                    order_type: OrderType::Limit(LimitOrder {
                        tif: TimeInForce::Gtc,
                    }),
                    cloid: None,
                }],
                grouping: OrderGrouping::Na,
                builder: None,
            }),
            Default::default(),
        )
        .await?;
    let _ = result;
    Ok(())
}
