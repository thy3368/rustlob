use std::time::Duration;

use example_veldra_api_gateway::Network;
use example_veldra_api_gateway::application::{
    Address, CancelResponse, CancelStatus, ExchangeAction, ExchangeError, ExchangeExecutor,
    ExchangeResult, Nonce, OrderGrouping, OrderReference, OrderRequest, OrderResponse, OrderStatus,
    SigningContext,
};
use futures_util::future::join_all;
use hotstuff_demo_v3::CommandResult;
use tokio::runtime::Handle;
use tokio::sync::Semaphore;
use tokio::time::timeout;

use super::authorization::Nonces;
use super::{command_mapper, receipt_mapper};
use crate::api_server_v2::committed_state::CommittedStateReader;
use crate::api_server_v2::config::Settings;
use crate::cluster::InProcessLeaderTransport;
use crate::{Command, CommandTransport, CommittedExecution};
pub struct HotStuffExchangeExecutor {
    transport: InProcessLeaderTransport,
    reader: CommittedStateReader,
    buyer: String,
    network: Network,
    timeout: Duration,
    nonces: Nonces,
    slots: Semaphore,
}
impl HotStuffExchangeExecutor {
    pub fn new(
        transport: InProcessLeaderTransport,
        reader: CommittedStateReader,
        c: &Settings,
    ) -> Self {
        Self {
            transport,
            reader,
            buyer: c.buyer.clone(),
            network: c.network,
            timeout: c.timeout,
            nonces: Nonces::default(),
            slots: Semaphore::new(16),
        }
    }
    async fn submit_action(
        &self,
        action: ExchangeAction,
        signer: Address,
        nonce: Nonce,
    ) -> Result<ExchangeResult, ExchangeError> {
        match action {
            ExchangeAction::Order(a) if a.grouping == OrderGrouping::Na && a.builder.is_none() => {
                self.submit_orders(signer, nonce, &a.orders).await
            }
            ExchangeAction::Cancel(a) => {
                let cancels = a
                    .cancels
                    .into_iter()
                    .map(|x| (x.asset.0, OrderReference::Oid(x.oid)));
                self.submit_cancels(signer, nonce, cancels).await
            }
            ExchangeAction::CancelByCloid(a) => {
                let cancels = a
                    .cancels
                    .into_iter()
                    .map(|x| (x.asset.0, OrderReference::Cloid(x.cloid)));
                self.submit_cancels(signer, nonce, cancels).await
            }
            _ => Err("Unsupported consensus action or grouping"),
        }
    }
    async fn submit_and_wait_visible(
        &self,
        cmd: Command,
    ) -> Result<CommittedExecution, ExchangeError> {
        let receipt = self
            .transport
            .submit_and_wait_commit(cmd)
            .await
            .map_err(|_| "Consensus submission failed")?;
        self.reader.visible(receipt.height).await?;
        Ok(receipt)
    }
    async fn submit_orders(
        &self,
        signer: Address,
        nonce: Nonce,
        orders: &[OrderRequest],
    ) -> Result<ExchangeResult, ExchangeError> {
        let snapshot = self.reader.latest()?;
        let snapshot_ref = &snapshot;
        let pending = orders.iter().enumerate().map(|(i, order)| async move {
            let cmd = command_mapper::map(order, signer, nonce, i, &snapshot_ref.state)?;
            let receipt = self.submit_and_wait_visible(cmd).await?;
            let arena = common_entity::Bump::new();
            let result = receipt
                .result(&arena)
                .map_err(|_| "Invalid place receipt")?;
            match result {
                CommandResult::Place(Ok(changes)) => receipt_mapper::map_place(&changes),
                CommandResult::Place(Err(error)) => {
                    Ok(OrderStatus::Error(receipt_mapper::error_text(&error)?))
                }
                CommandResult::Cancel(_) => Err("Invalid place receipt"),
            }
        });
        let statuses = join_all(pending)
            .await
            .into_iter()
            .map(|x| x.unwrap_or_else(|e| OrderStatus::Error(e.into())))
            .collect();
        Ok(ExchangeResult::Order(OrderResponse { statuses }))
    }
    async fn submit_cancels(
        &self,
        signer: Address,
        nonce: Nonce,
        cancels: impl IntoIterator<Item = (u64, OrderReference)>,
    ) -> Result<ExchangeResult, ExchangeError> {
        let pending = cancels
            .into_iter()
            .enumerate()
            .map(|(i, (asset, id))| async move {
                let reference = match id {
                    OrderReference::Oid(id) => example_core_use_case::OrderId::Oid(id.0),
                    OrderReference::Cloid(cloid) => {
                        example_core_use_case::OrderId::cloid(&cloid.to_string())
                            .map_err(|_| "Invalid cloid")?
                    }
                };
                let _snapshot = self.reader.latest()?;
                let cmd = command_mapper::map_cancel(signer, nonce, i, asset, reference)?;
                let receipt = self.submit_and_wait_visible(cmd).await?;
                let arena = common_entity::Bump::new();
                let result = receipt
                    .result(&arena)
                    .map_err(|_| "Invalid cancel receipt")?;
                match result {
                    CommandResult::Cancel(Ok(changes)) => receipt_mapper::map_cancel(&changes),
                    CommandResult::Cancel(Err(e)) => {
                        Ok(CancelStatus::Error(receipt_mapper::error_text(&e)?))
                    }
                    _ => Err("Invalid cancel receipt"),
                }
            });
        let statuses = join_all(pending)
            .await
            .into_iter()
            .map(|x| x.unwrap_or_else(|e| CancelStatus::Error(e.into())))
            .collect();
        Ok(ExchangeResult::Cancel(CancelResponse { statuses }))
    }
}
impl ExchangeExecutor for HotStuffExchangeExecutor {
    fn network(&self) -> Network {
        self.network
    }
    fn execute(
        &self,
        action: ExchangeAction,
        signing: SigningContext,
        nonce: Nonce,
        vault: Option<Address>,
    ) -> Result<ExchangeResult, ExchangeError> {
        let rt = Handle::try_current().map_err(|_| "Runtime unavailable")?;
        let _slot = self.slots.try_acquire().map_err(|_| "Consensus busy")?;
        self.nonces
            .authorize(&self.buyer, &signing, nonce, vault, action.signing_kind())?;
        let submit = self.submit_action(action, signing.signer, nonce);
        tokio::task::block_in_place(|| {
            rt.block_on(async {
                timeout(self.timeout, submit)
                    .await
                    .map_err(|_| "Commit timeout, outcome unknown. Query status before retrying")?
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use example_veldra_api_gateway::application::now;
    use serde_json::json;

    use super::*;
    use crate::{cluster, network};

    #[test]
    fn execution_guards_preserve_nonce_and_pending_command() -> crate::Result<()> {
        let signer = Address([1; 20]);
        let settings = Settings {
            addr: ([127, 0, 0, 1], 0).into(),
            network: Network::Testnet,
            buyer: signer.to_string(),
            timeout: Duration::from_millis(50),
        };
        let nodes = cluster::start(network::StubNetwork, InProcessLeaderTransport::default())?;
        // 使用独立的提交队列，让请求保持待提交状态。
        let transport = InProcessLeaderTransport::default();
        let reader = CommittedStateReader::start(&nodes)?;
        let executor = HotStuffExchangeExecutor::new(transport.clone(), reader, &settings);
        let nonce = Nonce(now());
        let action: ExchangeAction =
            serde_json::from_value(json!({"type":"cancel","cancels":[{"a":10000,"o":1}]}))?;
        let execute = |signer| {
            executor
                .execute(
                    action.clone(),
                    SigningContext {
                        signer,
                        cosigners: vec![],
                    },
                    nonce,
                    None,
                )
                .err()
        };

        assert_eq!(execute(signer), Some("Runtime unavailable"));
        tokio::runtime::Runtime::new()?.block_on(async {
            let slots = executor.slots.try_acquire_many(16)?;
            assert_eq!(execute(signer), Some("Consensus busy"));
            drop(slots);
            assert_eq!(execute(Address([2; 20])), Some("Unauthorized buyer"));
            assert_eq!(transport.pending_count().await, 0);

            assert_eq!(
                execute(signer),
                Some("Commit timeout, outcome unknown. Query status before retrying")
            );
            assert_eq!(executor.slots.available_permits(), 16);
            assert_eq!(transport.pending_count().await, 1);
            assert_eq!(execute(signer), Some("Duplicate or stale nonce"));
            assert_eq!(transport.pending_count().await, 1);
            crate::Result::Ok(())
        })?;
        Ok(())
    }
}
