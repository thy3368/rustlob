use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ed25519_dalek::SigningKey;
use hotstuff_rs::events::{CommitBlockEvent, InsertBlockEvent};
use hotstuff_rs::replica::{Replica, ReplicaSpec};
use hotstuff_rs::types::data_types::CryptoHash;
use use_case_executor::trading::spot::v3::build_spot_block_executor_v3::SpotBlockCommandV2;

use crate::network::tcp_network::TcpNetwork;
use crate::node::demo_runtime::{
    DemoResult, MemDB, NODE_COUNT, NodeHealth, SpotOrderApp, decode_payload,
    demo_replica_configuration, demo_validator_set_state, deterministic_signing_keys,
};
use crate::node::http_server::start_http_server_with_health;

pub struct TcpNodeConfig {
    pub node_index: usize,
    pub http_addr: SocketAddr,
    pub peer_addrs: Vec<SocketAddr>,
}

pub fn run_tcp_node(config: TcpNodeConfig) -> DemoResult<()> {
    if config.node_index >= NODE_COUNT {
        return Err(format!(
            "HOTSTUFF_DEMO_NODE_INDEX={} 超出范围，当前 demo 只支持 0..{}",
            config.node_index,
            NODE_COUNT - 1
        )
        .into());
    }
    if config.peer_addrs.len() != NODE_COUNT {
        return Err(format!(
            "peer_addrs 长度必须为 {NODE_COUNT}，当前为 {}",
            config.peer_addrs.len()
        )
        .into());
    }

    let signing_keys = deterministic_signing_keys();
    let verifying_keys = signing_keys
        .iter()
        .map(SigningKey::verifying_key)
        .collect::<Vec<_>>();
    let my_signing_key = signing_keys[config.node_index].clone();
    let my_verifying_key = verifying_keys[config.node_index];
    let my_tcp_addr = config.peer_addrs[config.node_index];
    let peer_map = verifying_keys
        .iter()
        .copied()
        .zip(config.peer_addrs.iter().copied())
        .collect::<HashMap<_, _>>();

    let kv_store = MemDB::new();
    Replica::initialize(
        kv_store.clone(),
        SpotOrderApp::initial_app_state(),
        demo_validator_set_state(&verifying_keys),
    );

    let request_queue = Arc::new(Mutex::new(Vec::<SpotBlockCommandV2>::new()));
    let health = Arc::new(Mutex::new(NodeHealth::Healthy));
    let network = TcpNetwork::bind_with_health(
        my_verifying_key,
        my_tcp_addr,
        peer_map,
        Some(Arc::clone(&health)),
    )?;
    let configuration = demo_replica_configuration(my_signing_key);
    let node_index = config.node_index;
    let payload_block_hashes = Arc::new(Mutex::new(HashSet::<CryptoHash>::new()));
    let inserted_payload_block_hashes = Arc::clone(&payload_block_hashes);
    let committed_payload_block_hashes = Arc::clone(&payload_block_hashes);

    let app = SpotOrderApp::with_health(Arc::clone(&request_queue), Arc::clone(&health));
    let replica = ReplicaSpec::builder()
        .app(app)
        .network(network)
        .kv_store(kv_store)
        .configuration(configuration)
        .on_insert_block(move |event: &InsertBlockEvent| {
            let has_requests = decode_payload(&event.block.data)
                .map(|payload| !payload.commands.items.is_empty())
                .unwrap_or(false);
            if has_requests {
                if let Ok(mut hashes) = inserted_payload_block_hashes.lock() {
                    hashes.insert(event.block.hash);
                }
                println!(
                    "[hotstuff_tcp_node:{node_index}] block inserted: height={}",
                    event.block.height
                );
            }
        })
        .on_commit_block(move |event: &CommitBlockEvent| {
            if let Ok(mut hashes) = committed_payload_block_hashes.lock() {
                if hashes.remove(&event.block) {
                    println!("[hotstuff_tcp_node:{node_index}] payload block committed");
                }
            }
        })
        .build()
        .start();

    let http_server =
        start_http_server_with_health(config.http_addr, request_queue, Arc::clone(&health))?;
    println!(
        "[hotstuff_tcp_node:{}] 已启动单节点 replica，tcp={}, http=http://{}",
        config.node_index, my_tcp_addr, config.http_addr
    );

    let mut replica = Some(replica);
    let _http_server = http_server;
    loop {
        if health
            .lock()
            .is_ok_and(|state| matches!(*state, NodeHealth::Quarantined { .. }))
        {
            eprintln!(
                "[hotstuff_tcp_node:{}] 本地状态校验失败，停止 Replica",
                config.node_index
            );
            drop(replica.take());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
