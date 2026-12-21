use std::time::Duration;

use hotstuff_demo_v3::{CommandResult, CommittedExecution, SubmitError};
use tokio::time::{sleep, timeout};

use super::InProcessLeaderTransport;

#[tokio::test(flavor = "multi_thread")]
async fn committed_results_match_direct_execution_and_all_nodes_converge() -> crate::Result<()> {
    let transport = InProcessLeaderTransport::default();
    let [place, cancel] = crate::test_support::examples(2)?;
    // 启动节点前依次轮询到等待回执，确保撤单和下单进入同一区块。
    let mut bad_task = std::pin::pin!(transport.submit_and_wait_commit(cancel.clone()));
    let mut good_task = std::pin::pin!(transport.submit_and_wait_commit(place.clone()));
    assert!(futures_util::poll!(&mut bad_task).is_pending());
    assert!(futures_util::poll!(&mut good_task).is_pending());
    assert_eq!(transport.pending_count().await, 2);

    let nodes = tokio::task::block_in_place(|| {
        super::start(crate::network::StubNetwork, transport.clone())
    })?;
    assert_eq!(nodes.len(), 4);
    let (bad, good) = timeout(Duration::from_secs(15), async {
        tokio::join!(bad_task, good_task)
    })
    .await?;
    let bad = bad.map_err(|_| "bad submission")?;
    let good = good.map_err(|_| "good submission")?;
    let arena = common_entity::Bump::new();
    assert!(matches!(
        bad.result(&arena).map_err(|_| "bad receipt")?,
        CommandResult::Cancel(Err(_))
    ));
    assert!(matches!(
        good.result(&arena).map_err(|_| "good receipt")?,
        CommandResult::Place(Ok(_))
    ));
    assert_eq!(good.height, bad.height);
    crate::validators::tests::compare_direct(None, &[cancel, place], &[&bad, &good])?;

    for node in &nodes {
        for receipt in [&bad, &good] {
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
async fn timeout_keeps_command_and_reserves_request_id() -> crate::Result<()> {
    let transport = InProcessLeaderTransport::default();
    let [place, _] = crate::test_support::examples(3)?;
    assert!(
        timeout(
            Duration::from_millis(20),
            transport.submit_and_wait_commit(place.clone())
        )
        .await
        .is_err()
    );
    assert_eq!(transport.pending_count().await, 1);
    assert!(matches!(
        transport.submit_and_wait_commit(place.clone()).await,
        Err(SubmitError::Duplicate)
    ));
    let mut invalid = place;
    invalid.request_id = " ".into();
    assert!(matches!(
        transport.submit_and_wait_commit(invalid).await,
        Err(SubmitError::InvalidId)
    ));
    Ok(())
}
