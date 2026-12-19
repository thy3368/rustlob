use std::time::Duration;

use reqwest::{Client, StatusCode};
use tokio::time::{sleep, timeout};

use crate::cluster::{self, InProcessLeaderTransport};
use crate::{CommittedExecution, api_server, network};

async fn read_receipt(id: &str, response: reqwest::Response) -> crate::Result<CommittedExecution> {
    let bytes = response.error_for_status()?.bytes().await?;
    CommittedExecution::from_bytes(id, bytes.to_vec()).map_err(|_| "invalid receipt".into())
}

async fn server(
    transport: InProcessLeaderTransport,
    limit: Duration,
) -> crate::Result<(Client, String)> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}/commands", listener.local_addr()?);
    let router = api_server::router(transport, limit);
    tokio::spawn(async move { axum::serve(listener, router).await });
    Ok((
        Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(20))
            .build()?,
        url,
    ))
}

#[tokio::test(flavor = "multi_thread")]
async fn http_waits_for_commit_and_matches_concurrent_results() -> crate::Result<()> {
    let transport = InProcessLeaderTransport::default();
    let (http, url) = server(transport.clone(), Duration::from_secs(15)).await?;
    let [place, cancel] = hotstuff_demo_v3::examples(1)?;

    // 先让撤单入队，确保同块中一个业务失败、一个成功。
    let rejected = tokio::spawn(http.post(&url).json(&cancel).send());
    timeout(Duration::from_secs(2), async {
        while transport.pending_count().await == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    let accepted = tokio::spawn(http.post(&url).json(&place).send());
    timeout(Duration::from_secs(2), async {
        while transport.pending_count().await != 2 {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    assert_eq!(
        http.post(&url).json(&place).send().await?.status(),
        StatusCode::CONFLICT
    );
    assert!(!rejected.is_finished() && !accepted.is_finished());

    let nodes = tokio::task::block_in_place(|| cluster::start(network::StubNetwork, transport))?;
    assert_eq!(nodes.len(), 4);
    let bad = read_receipt(&cancel.request_id, rejected.await??).await?;
    let good = read_receipt(&place.request_id, accepted.await??).await?;
    let arena = common_entity::Bump::new();
    assert_eq!(bad.request_id, cancel.request_id);
    assert!(!bad.result(&arena).map_err(|_| "result")?.is_ok());
    assert_eq!(good.request_id, place.request_id);
    assert!(good.result(&arena).map_err(|_| "result")?.is_ok());
    assert_eq!(good.height, bad.height);

    assert_eq!(
        serde_json::to_value(bad.result(&arena).map_err(|_| "result")?)?
            .pointer("/Cancel/Err/LoadState")
            .and_then(serde_json::Value::as_str),
        Some("OrderNotFound")
    );
    let parent = crate::validators::tests::compare_direct(
        None,
        &[cancel.clone(), place.clone()],
        &[&bad, &good],
    )?;
    let mut retry = cancel;
    retry.request_id = "cancel-2".into();
    let response = http
        .post(&url)
        .json(&retry)
        .send()
        .await?
        .error_for_status()?;
    let cancelled = read_receipt(&retry.request_id, response).await?;
    assert_eq!(cancelled.request_id, retry.request_id);
    assert!(
        cancelled.result(&arena).map_err(|_| "result")?.is_ok() && cancelled.height > good.height
    );
    crate::validators::tests::compare_direct(Some(parent), &[retry], &[&cancelled])?;
    assert_eq!(
        http.post(&url).json(&place).send().await?.status(),
        StatusCode::CONFLICT
    );

    for node in &nodes {
        for receipt in [&bad, &good, &cancelled] {
            let key = format!("receipt/{}", receipt.request_id);
            let bytes = timeout(Duration::from_secs(5), async {
                loop {
                    if let Some(bytes) = tokio::task::block_in_place(|| {
                        node.block_tree_camera()
                            .snapshot()
                            .committed_app_state(key.as_bytes())
                    }) {
                        break bytes;
                    }
                    sleep(Duration::from_millis(10)).await;
                }
            })
            .await?;
            assert_eq!(
                &CommittedExecution::from_bytes(&receipt.request_id, bytes)
                    .map_err(|_| "receipt")?,
                receipt
            );
        }
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn timeout_keeps_in_flight_command_and_reserves_id() -> crate::Result<()> {
    let transport = InProcessLeaderTransport::default();
    let (http, url) = server(transport.clone(), Duration::from_millis(20)).await?;
    let [mut place, _] = hotstuff_demo_v3::examples(1)?;
    let response = http.post(&url).json(&place).send().await?;
    assert_eq!(response.status(), StatusCode::GATEWAY_TIMEOUT);
    assert!(response.text().await?.contains("仍可能执行"));
    assert_eq!(transport.pending_count().await, 1);
    assert_eq!(
        http.post(&url).json(&place).send().await?.status(),
        StatusCode::CONFLICT
    );
    place.request_id = " ".into();
    assert_eq!(
        http.post(&url).json(&place).send().await?.status(),
        StatusCode::BAD_REQUEST
    );
    Ok(())
}
