use std::time::Duration;

use example_veldra_api_gateway::Network;
use example_veldra_api_gateway::application::{
    CancelResponse, CancelStatus, ExchangeCommand, ExchangeError, ExchangeExecutor, ExchangeResult,
    OrderReference, OrderResponse, OrderStatus, VerifiedAction,
};
use futures_util::future::join_all;
use tokio::runtime::Handle;
use tokio::sync::Semaphore;
use tokio::time::timeout;

use super::authorization::Nonces;
use super::{command_mapper, receipt_mapper};
use crate::CommandTransport;
use crate::api_server_v2::committed_state::CommittedStateReader;
use crate::api_server_v2::config::Settings;
use crate::cluster::InProcessLeaderTransport;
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
    async fn submit_orders(
        &self,
        r: &VerifiedAction,
        total: usize,
    ) -> Result<ExchangeResult, ExchangeError> {
        let snapshot = self.reader.latest()?;
        let snapshot_ref = &snapshot;
        let pending = (0..total).map(|i| async move {
            let cmd = command_mapper::map(r, i, &snapshot_ref.state)?;
            let receipt = self
                .transport
                .submit_and_wait_commit(cmd)
                .await
                .map_err(|_| "Consensus submission failed")?;
            self.reader.visible(receipt.height).await?;
            receipt_mapper::status(receipt.result)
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
        r: &VerifiedAction,
        cancels: Vec<(usize, u64, OrderReference)>,
    ) -> Result<ExchangeResult, ExchangeError> {
        let pending = cancels.into_iter().map(|(i, asset, id)| async move {
            let reference = match id {
                OrderReference::Oid(id) => example_core_use_case::OrderId::Oid(id.0),
                OrderReference::Cloid(cloid) => {
                    example_core_use_case::OrderId::cloid(&cloid.to_string())
                        .map_err(|_| "Invalid cloid")?
                }
            };
            let _snapshot = self.reader.latest()?;
            let cmd = command_mapper::map_cancel(r, i, asset, reference)?;
            let receipt = self
                .transport
                .submit_and_wait_commit(cmd)
                .await
                .map_err(|_| "Consensus submission failed")?;
            self.reader.visible(receipt.height).await?;
            match receipt.result {
                hotstuff_demo_v3::CommandResult::Cancel(Ok(_)) => Ok(CancelStatus::Success),
                hotstuff_demo_v3::CommandResult::Cancel(Err(e)) => {
                    Ok(CancelStatus::Error(e.to_string()))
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
    fn execute(&self, r: VerifiedAction) -> Result<ExchangeResult, ExchangeError> {
        let action = r.action.clone();
        let rt = Handle::try_current().map_err(|_| "Runtime unavailable")?;
        let _slot = self.slots.try_acquire().map_err(|_| "Consensus busy")?;
        self.nonces.authorize(&self.buyer, &r)?;
        tokio::task::block_in_place(|| {
            rt.block_on(async{
timeout(self.timeout,async{
match action{
ExchangeCommand::Order(a)=>{
if a.grouping!=example_veldra_api_gateway::application::exchange::OrderGrouping::Na||a.builder.is_some(){return Err("Unsupported consensus action or grouping")}
self.submit_orders(&r,a.orders.len()).await
}
ExchangeCommand::Cancel(a)=>self.submit_cancels(&r,a.cancels.into_iter().enumerate().map(|(i,x)|(i,x.asset.0,OrderReference::Oid(x.oid))).collect()).await,
ExchangeCommand::CancelByCloid(a)=>self.submit_cancels(&r,a.cancels.into_iter().enumerate().map(|(i,x)|(i,x.asset.0,OrderReference::Cloid(x.cloid))).collect()).await,
_=>Err("Unsupported consensus action or grouping")
}
}).await.map_err(|_|"Commit timeout, outcome unknown. Query status before retrying")?
})
        })
    }
}
