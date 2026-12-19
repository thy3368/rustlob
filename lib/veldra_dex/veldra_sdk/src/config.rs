use std::time::Duration;

use crate::Network;

#[derive(Clone)]
pub struct ClientConfig {
    pub(crate) base_url: String,
    pub(crate) path: String,
    pub(crate) network: Network,
    pub(crate) chain_id: String,
    pub(crate) timeout: Duration,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            base_url: String::from("http://127.0.0.1:8080"),
            path: String::from("/exchange"),
            network: Network::Testnet,
            chain_id: String::from("0x66eee"),
            timeout: Duration::from_secs(30),
        }
    }
}
