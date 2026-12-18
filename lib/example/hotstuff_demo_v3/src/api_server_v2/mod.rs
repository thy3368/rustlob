mod backend;
mod committed_state;
mod config;
mod exchange;
mod info;
pub(crate) mod transport;
mod ws;
pub use backend::HotStuffBackend;
pub use config::Settings;

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use example_veldra_api_gateway::Network;
    use example_veldra_api_gateway::application::*;
    use serde_json::{Value, json};

    use super::config::LOCAL;
    use super::{HotStuffBackend, Settings};
    use crate::cluster::{self, InProcessLeaderTransport};
    use crate::network;
    fn settings() -> Settings {
        Settings {
            addr: ([127, 0, 0, 1], 0).into(),
            network: Network::Testnet,
            buyer: LOCAL.into(),
            timeout: Duration::from_secs(15),
        }
    }
    fn action(action: &Value, nonce: u64) -> VerifiedAction<'_> {
        VerifiedAction {
            signer: LOCAL.into(),
            vault: None,
            cosigners: vec![],
            action,
            nonce,
        }
    }
    fn order() -> Value {
        json!({"type":"order","grouping":"na","orders":[{"a":10000,"b":true,"r":false,"p":"100.25","s":"2","t":{"limit":{"tif":"Gtc"}}}]})
    }
    mod consistency;
    mod exchange;
    mod info;
    mod websocket;
}
