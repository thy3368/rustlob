use std::time::Duration;

use ed25519_dalek::{SigningKey, VerifyingKey};
use hotstuff_rs::replica::{Configuration, Replica};
use hotstuff_rs::types::data_types::{BufferSize, ChainID, EpochLength, Power};
use hotstuff_rs::types::validator_set::{ValidatorSet, ValidatorSetState};

#[cfg(test)]
mod tests;
mod transport;
pub use transport::InProcessLeaderTransport;

use crate::network::NetworkFactory;
use crate::storage::Store;
use crate::validators;
pub const NODES: usize = 4;

pub fn start(
    factory: impl NetworkFactory,
    transport: InProcessLeaderTransport,
) -> crate::Result<Vec<Replica<Store>>> {
    let mut keys: Vec<_> = (0..NODES)
        .map(|_| SigningKey::generate(&mut rand_core::OsRng))
        .collect();
    let mut set = ValidatorSet::new();
    for key in &keys {
        set.put(&key.verifying_key(), Power::new(1));
    }
    keys.sort_by_key(|key| set.position(&key.verifying_key()));
    let peers: Vec<VerifyingKey> = set.validators().copied().collect();
    let endpoints = factory.create(&peers)?;
    if endpoints.len() != NODES {
        return Err("每个验证器需要一个网络端点".into());
    }
    let membership = ValidatorSetState::new(set.clone(), set, None, true);
    let genesis = validators::genesis()?;
    Ok(keys
        .into_iter()
        .zip(endpoints)
        .enumerate()
        .map(|(index, (key, network))| {
            let store = Store::default();
            Replica::initialize(store.clone(), genesis.clone(), membership.clone());
            validators::start(index, store, network, configuration(key), transport.clone())
        })
        .collect())
}
fn configuration(signing_key: SigningKey) -> Configuration {
    Configuration::builder()
        .me(signing_key)
        .chain_id(ChainID::new(7))
        .block_sync_request_limit(10)
        .block_sync_server_advertise_time(Duration::from_secs(10))
        .block_sync_response_timeout(Duration::from_secs(3))
        .block_sync_blacklist_expiry_time(Duration::from_secs(10))
        .block_sync_trigger_min_view_difference(2)
        .block_sync_trigger_timeout(Duration::from_secs(60))
        .progress_msg_buffer_capacity(BufferSize::new(1024 * 1024))
        .epoch_length(EpochLength::new(50))
        .max_view_time(Duration::from_millis(1500))
        .log_events(false)
        .build()
}
