use std::sync::Arc;

use hotstuff_rs::replica::Replica;

use super::Settings;
use super::committed_state::CommittedStateReader;
use super::exchange::HotStuffExchangeExecutor;
use super::info::HotStuffInfoProvider;
use super::ws::HotStuffEventsSource;
use crate::cluster::InProcessLeaderTransport;
use crate::storage::Store;

pub struct HotStuffBackend {
    pub exchange: Arc<HotStuffExchangeExecutor>,
    pub info: Arc<HotStuffInfoProvider>,
    pub events: Arc<HotStuffEventsSource>,
}
impl HotStuffBackend {
    pub fn new(
        transport: InProcessLeaderTransport,
        nodes: &[Replica<Store>],
        c: &Settings,
    ) -> crate::Result<Self> {
        let reader = CommittedStateReader::start(nodes)?;
        let info = Arc::new(HotStuffInfoProvider {
            reader: reader.clone(),
            buyer: c.buyer.clone(),
        });
        let events = Arc::new(HotStuffEventsSource::new(Arc::clone(&info)));
        Ok(Self {
            exchange: Arc::new(HotStuffExchangeExecutor::new(transport, reader, c)),
            info,
            events,
        })
    }
}
