use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use hotstuff_demo_v3::{Command, CommittedExecution, SubmitError};
use tokio::sync::{Mutex, oneshot};

use super::NODES;

#[derive(Clone, Default)]
pub struct InProcessLeaderTransport(Arc<Mutex<Routing>>);

type CommitResult = Result<CommittedExecution, SubmitError>;

#[derive(Default)]
struct Routing {
    view: u64,
    // 保留已用 ID，序号同时确定并发提交的入队顺序。
    sequence: HashMap<String, usize>,
    pending: BTreeMap<usize, (Command, oneshot::Sender<CommitResult>)>,
}

impl InProcessLeaderTransport {
    async fn enqueue(
        &self,
        command: Command,
    ) -> Result<oneshot::Receiver<CommitResult>, SubmitError> {
        if command.request_id.trim().is_empty() {
            return Err(SubmitError::InvalidId);
        }
        let mut state = self.0.lock().await;
        let seq = state.sequence.len();
        if state.sequence.contains_key(&command.request_id) {
            return Err(SubmitError::Duplicate);
        }
        let (tx, rx) = oneshot::channel();
        state.sequence.insert(command.request_id.clone(), seq);
        state.pending.insert(seq, (command, tx));
        Ok(rx)
    }

    #[cfg(test)]
    pub async fn pending_count(&self) -> usize {
        self.0.lock().await.pending.len()
    }

    // 以下同步入口只由 HotStuff 自有线程调用。
    pub fn advance(&self, view: u64) {
        let mut state = self.0.blocking_lock();
        state.view = state.view.max(view);
    }

    // 等权 IWRR 按 ValidatorSet 顺序轮转。只允许当前 Leader 拉取，
    // 提案不出队，因此换 view 后新 Leader 能重新检查整条待提交队列。
    pub fn commands(&self, node: usize, view: u64) -> Vec<Command> {
        let mut state = self.0.blocking_lock();
        state.view = state.view.max(view);
        if view != state.view || node != view.rem_euclid(NODES as u64) as usize {
            return Vec::default();
        }
        state.pending.values().map(|(cmd, _)| cmd.clone()).collect()
    }

    pub fn committed(&self, request_id: &str, receipt: CommitResult) {
        let sender = {
            let mut state = self.0.blocking_lock();
            let Some(&seq) = state.sequence.get(request_id) else {
                return;
            };
            state.pending.remove(&seq)
        };
        // 多节点重复通知只唤醒一次。HTTP 超时或断开仅关闭接收端。
        if let Some((_, tx)) = sender {
            let _ = tx.send(receipt);
        }
    }
}

impl InProcessLeaderTransport {
    pub async fn submit_and_wait_commit(
        &self,
        command: Command,
    ) -> Result<CommittedExecution, SubmitError> {
        self.enqueue(command)
            .await?
            .await
            .map_err(|_| SubmitError::Unavailable)?
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use common_entity::ExecutionErrorV4;
    use example_outbound_adapter::database::CancelSpotOrderBuildBlockSourceError::OrderNotFound;
    use hotstuff_demo_v3::{CommandResult, CommittedReceipt};
    use tokio::time::{sleep, timeout};

    use super::*;

    #[test]
    fn leader_handoff_preserves_pending_until_first_commit() -> crate::Result<()> {
        let transport = InProcessLeaderTransport::default();
        let [place, cancel] = crate::test_support::examples(1)?;
        let runtime = tokio::runtime::Builder::new_current_thread().build()?;
        let mut first = runtime
            .block_on(transport.enqueue(place))
            .map_err(|_| "place failed")?;
        assert_eq!(transport.commands(0, 0).len(), 1);
        transport.advance(5);
        let mut second = runtime
            .block_on(transport.enqueue(cancel))
            .map_err(|_| "cancel failed")?;
        transport.advance(4);
        assert!(transport.commands(0, 4).is_empty());
        assert!(transport.commands(2, 5).is_empty());
        let batch = transport.commands(1, 5);
        assert_eq!(batch.len(), 2);
        assert_eq!(batch.first().ok_or("empty batch")?.request_id, "place-1");
        assert!(matches!(
            first.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        ));
        let expected = CommandResult::Cancel(Err(ExecutionErrorV4::LoadState(OrderNotFound)));
        for height in 8..12 {
            let bytes = serde_json::to_vec(&CommittedReceipt {
                request_id: "cancel-1".into(),
                height,
                result: &expected,
            })?;
            transport.committed(
                "cancel-1",
                CommittedExecution::from_bytes("cancel-1", bytes),
            );
        }
        let receipt = second.try_recv()?.map_err(|_| "invalid receipt")?;
        assert_eq!(receipt.request_id, "cancel-1");
        assert_eq!(receipt.height, 8);
        let arena = common_entity::Bump::new();
        assert_eq!(
            receipt.result(&arena).map_err(|_| "cancel result")?,
            expected
        );
        assert!(matches!(
            first.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        ));
        assert_eq!(transport.commands(2, 6).len(), 1);
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn committed_results_match_direct_execution_and_all_nodes_converge() -> crate::Result<()>
    {
        let transport = InProcessLeaderTransport::default();
        let [place, cancel] = crate::test_support::examples(2)?;
        let bad_transport = transport.clone();
        let bad_command = cancel.clone();
        let bad_task =
            tokio::spawn(async move { bad_transport.submit_and_wait_commit(bad_command).await });
        timeout(Duration::from_secs(2), async {
            while transport.pending_count().await == 0 {
                tokio::task::yield_now().await;
            }
        })
        .await?;
        let good_transport = transport.clone();
        let good_command = place.clone();
        let good_task =
            tokio::spawn(async move { good_transport.submit_and_wait_commit(good_command).await });
        timeout(Duration::from_secs(2), async {
            while transport.pending_count().await != 2 {
                tokio::task::yield_now().await;
            }
        })
        .await?;

        let nodes = tokio::task::block_in_place(|| {
            crate::cluster::start(crate::network::StubNetwork, transport)
        })?;
        assert_eq!(nodes.len(), 4);
        let bad = bad_task.await?.map_err(|_| "bad submission")?;
        let good = good_task.await?.map_err(|_| "good submission")?;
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
        crate::validators::tests::compare_direct(
            None,
            &[cancel.clone(), place.clone()],
            &[&bad, &good],
        )?;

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
                transport.clone().submit_and_wait_commit(place.clone())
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
}
