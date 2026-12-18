mod event_replay;
mod exchange_simulator;
mod query_provider;
use std::sync::Arc;

pub use exchange_simulator::OfflineExchange;
use query_provider::Snapshots;

use crate::Config;
use crate::application::*;
pub struct OfflineBackend {
    exchange: Arc<OfflineExchange>,
    info: Arc<Snapshots>,
}
impl OfflineBackend {
    pub fn load(config: &Config) -> std::io::Result<Self> {
        let exchange = OfflineExchange::load(config)?;
        let info = Arc::new(Snapshots::load(exchange.clone())?);
        Ok(Self { exchange, info })
    }
    pub fn exchange(&self) -> Arc<dyn ExchangeExecutor> {
        self.exchange.clone()
    }
    pub fn info(&self) -> Arc<dyn InfoProvider> {
        self.info.clone()
    }
    pub fn events(&self) -> Arc<dyn EventSource> {
        Arc::new(event_replay::Replay(self.info.clone()))
    }
}
pub(super) const ASSETS: [(u64, &str, u64); 4] = [
    (0, "BTC", 65000),
    (1, "ETH", 3500),
    (10000, "@0", 25),
    (110000, "xyz:XYZ", 100),
];
