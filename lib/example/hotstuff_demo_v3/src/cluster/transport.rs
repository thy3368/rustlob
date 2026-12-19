use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use tokio::sync::{Mutex, oneshot};

use super::NODES;
use crate::{Command, CommandTransport, CommittedExecution, SubmitError};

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

impl CommandTransport for InProcessLeaderTransport {
    async fn submit_and_wait_commit(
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
    use common_entity::ExecutionErrorV4;
    use example_outbound_adapter::database::CancelSpotOrderBuildBlockSourceError::OrderNotFound;
    use hotstuff_demo_v3::{CommandResult, CommittedReceipt};

    use super::*;

    #[test]
    fn leader_handoff_preserves_pending_until_first_commit() -> crate::Result<()> {
        let transport = InProcessLeaderTransport::default();
        let [place, cancel] = hotstuff_demo_v3::examples(1)?;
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
}
