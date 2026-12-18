use std::time::Duration;

use example_veldra_api_gateway::Network;
use example_veldra_api_gateway::application::{ExchangeExecutor, Output, VerifiedAction};
use futures_util::future::join_all;
use serde_json::json;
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
    async fn submit(
        &self,
        r: &VerifiedAction<'_>,
        items: &[serde_json::Value],
        kind: &str,
    ) -> Output {
        let snapshot = self.reader.latest()?;
        let snapshot_ref = &snapshot;
        let pending = items.iter().enumerate().map(|(i, v)| async move {
            let cmd = command_mapper::map(r, i, v, &snapshot_ref.state)?;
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
            .map(|s| s.unwrap_or_else(|e| json!({"error":e})))
            .collect::<Vec<_>>();
        Ok(json!({"status":"ok","response":{"type":kind,"data":{"statuses":statuses}}}))
    }
}
impl ExchangeExecutor for HotStuffExchangeExecutor {
    fn network(&self) -> Network {
        self.network
    }
    fn execute(&self, r: VerifiedAction<'_>) -> Output {
        let (kind, items) = match r.action["type"].as_str() {
            Some("order") if r.action["grouping"] == "na" && r.action["builder"].is_null() => {
                ("order", &r.action["orders"])
            }
            Some("cancel" | "cancelByCloid") => ("cancel", &r.action["cancels"]),
            _ => return Err("Unsupported consensus action or grouping"),
        };
        let items = items.as_array().ok_or("Invalid batch")?;
        let _slot = self.slots.try_acquire().map_err(|_| "Consensus busy")?;
        self.nonces.authorize(&self.buyer, &r)?;
        let rt = Handle::try_current().map_err(|_| "Runtime unavailable")?;
        tokio::task::block_in_place(|| {
            rt.block_on(async {
                timeout(self.timeout, self.submit(&r, items, kind))
                    .await
                    .map_err(|_| "Commit timeout, outcome unknown. Query status before retrying")?
            })
        })
    }
}
