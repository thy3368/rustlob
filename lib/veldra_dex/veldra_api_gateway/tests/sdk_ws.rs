#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::indexing_slicing,
    reason = "网关与 SDK 联调测试需要构造本地服务并检查 wire 消息"
)]

use std::net::SocketAddr;
use std::time::Duration;

use example_veldra_api_gateway::{Config, ExchangeV5, HttpGateway, InfoV3, OfflineBackend, WsV2};
use tokio::net::TcpListener;
use veldra_sdk::{
    ExchangeAction, ExchangeClient, ExchangeResult, InfoRequest, InfoResponse, LocalSigner,
    Network, NoopAction, WsClient, WsSubscription,
};

#[tokio::test]
async fn sdk_subscribes_and_posts_info_through_offline_gateway() {
    let backend = OfflineBackend::load(&Config::default()).unwrap();
    let router = HttpGateway::new()
        .mount(ExchangeV5::new(backend.exchange()))
        .mount(InfoV3::new(backend.info()))
        .mount(WsV2::new(
            backend.exchange(),
            backend.info(),
            backend.events(),
        ))
        .into_router();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    let client = WsClient::builder()
        .base_url(format!("ws://{address}"))
        .heartbeat_interval(Duration::from_secs(3600))
        .connect()
        .await
        .unwrap();
    client
        .subscribe(WsSubscription::L2Book {
            coin: "BTC".into(),
            n_sig_figs: None,
            mantissa: None,
        })
        .await
        .unwrap();
    assert_eq!(client.next_event().await.unwrap().channel(), "l2Book");
    assert!(matches!(
        client
            .post_info(InfoRequest::AllMids { dex: None })
            .await,
        Ok(InfoResponse::AllMids(mids)) if mids.contains_key("BTC")
    ));
    let exchange = ExchangeClient::builder()
        .network(Network::Testnet)
        .signer(
            LocalSigner::from_hex(
                "0000000000000000000000000000000000000000000000000000000000000001",
            )
            .unwrap(),
        )
        .build()
        .unwrap();
    let signed = exchange
        .sign(ExchangeAction::Noop(NoopAction {}), Default::default())
        .await
        .unwrap();
    let action_result = client.post_action(signed).await;
    assert!(matches!(action_result, Ok(ExchangeResult::Default)));
    client.close().await.unwrap();
    server.abort();
}
