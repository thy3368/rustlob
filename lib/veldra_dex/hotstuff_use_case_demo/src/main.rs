use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ed25519_dalek::{SigningKey, VerifyingKey};
use example_core_use_case::entity::account::coin::Coin;
use example_core_use_case::entity::account::symbol::Symbol;
use example_core_use_case::entity::common::identifiers::OrderId;
use example_core_use_case::{
    CancelSpotOrderFsmV3Cmd, OrderGroupRelation, OrderSide, OrderTif, OrderType,
    PlaceSpotOrderPipelineV2Cmd,
};
use example_outbound_adapter::database::decode_build_block_state;
use hotstuff_rs::events::{
    CollectPCEvent, CommitBlockEvent, InsertBlockEvent, PhaseVoteEvent, ProposeEvent,
    ViewTimeoutEvent,
};
use hotstuff_rs::replica::{Replica, ReplicaSpec};
use hotstuff_use_case_demo::network::network_stub::mock_network_with_vote_broadcast;
use hotstuff_use_case_demo::node::demo_runtime::{
    CANCEL_RESULT_KEY, CANONICAL_STATE_KEY, DemoResult, MemDB, NODE_COUNT, PLACE_RESULT_KEY,
    SpotOrderApp, demo_replica_configuration, demo_validator_set_state, get_from_snapshot,
    state_root,
};
use hotstuff_use_case_demo::node::http_server::{DEFAULT_HTTP_ADDR, start_http_server};
use rust_decimal::Decimal;
use use_case_executor::trading::spot::v3::build_spot_block_executor_v3::SpotBlockCommandV2;

fn main() -> DemoResult<()> {
    println!("[hotstuff_use_case_demo] 启动 4 节点 HotStuff spot order use case demo");

    let mut rng = rand_core::OsRng;
    let signing_keys: Vec<SigningKey> = (0..NODE_COUNT)
        .map(|_| SigningKey::generate(&mut rng))
        .collect();
    let verifying_keys: Vec<VerifyingKey> =
        signing_keys.iter().map(SigningKey::verifying_key).collect();
    println!(
        "[hotstuff_use_case_demo] 生成 {} 个验证者密钥",
        verifying_keys.len()
    );

    let broadcast_votes =
        std::env::var("HOTSTUFF_DEMO_BROADCAST_VOTES").is_ok_and(|value| value == "1");
    let network_stubs =
        mock_network_with_vote_broadcast(verifying_keys.iter().copied(), broadcast_votes);
    let init_vs_state = demo_validator_set_state(&verifying_keys);
    let initial_app_state = SpotOrderApp::initial_app_state();
    let request_queues: Vec<Arc<Mutex<Vec<SpotBlockCommandV2>>>> = (0..NODE_COUNT)
        .map(|_| Arc::new(Mutex::new(Vec::new())))
        .collect();
    let inserted_payload_blocks = Arc::new(Mutex::new(0usize));
    let committed_blocks = Arc::new(Mutex::new(0usize));
    let payload_block_hashes = Arc::new(Mutex::new(std::collections::HashSet::new()));
    let mut replicas: Vec<Replica<MemDB>> = Vec::new();
    let trace_consensus =
        std::env::var("HOTSTUFF_DEMO_TRACE_CONSENSUS").is_ok_and(|value| value == "1");

    for index in 0..NODE_COUNT {
        let kv_store = MemDB::new();
        Replica::initialize(
            kv_store.clone(),
            initial_app_state.clone(),
            init_vs_state.clone(),
        );

        let inserted_payload_blocks_for_handler = Arc::clone(&inserted_payload_blocks);
        let committed_blocks_for_handler = Arc::clone(&committed_blocks);
        let inserted_hashes = Arc::clone(&payload_block_hashes);
        let committed_hashes = Arc::clone(&payload_block_hashes);
        let replica = ReplicaSpec::builder()
            .app(SpotOrderApp::new(Arc::clone(&request_queues[index])))
            .network(network_stubs[index].clone())
            .kv_store(kv_store)
            .configuration(demo_replica_configuration(signing_keys[index].clone()))
            .on_phase_vote(move |event: &PhaseVoteEvent| {
                if trace_consensus {
                    eprintln!(
                        "[node={index}] vote view={} phase={:?} block={:?}",
                        event.vote.view, event.vote.phase, event.vote.block
                    );
                }
            })
            .on_propose(move |event: &ProposeEvent| {
                if trace_consensus {
                    eprintln!(
                        "[node={index}] propose view={} height={} block={:?}",
                        event.proposal.view, event.proposal.block.height, event.proposal.block.hash
                    );
                }
            })
            .on_collect_pc(move |event: &CollectPCEvent| {
                if trace_consensus {
                    eprintln!(
                        "[node={index}] qc view={} phase={:?} block={:?}",
                        event.phase_certificate.view,
                        event.phase_certificate.phase,
                        event.phase_certificate.block
                    );
                }
            })
            .on_view_timeout(move |event: &ViewTimeoutEvent| {
                if trace_consensus {
                    eprintln!("[node={index}] timeout view={}", event.view);
                }
            })
            .on_insert_block(move |event: &InsertBlockEvent| {
                let has_requests =
                    hotstuff_use_case_demo::node::demo_runtime::decode_payload(&event.block.data)
                        .map(|payload| !payload.commands.items.is_empty())
                        .unwrap_or(false);
                if has_requests {
                    if let Ok(mut count) = inserted_payload_blocks_for_handler.lock() {
                        *count = count.saturating_add(1);
                    }
                    if let Ok(mut hashes) = inserted_hashes.lock() {
                        hashes.insert(event.block.hash);
                    }
                    println!(
                        "[hotstuff_use_case_demo] block inserted: height={}",
                        event.block.height
                    );
                }
            })
            .on_commit_block(move |_event: &CommitBlockEvent| {
                if committed_hashes
                    .lock()
                    .is_ok_and(|mut hashes| hashes.remove(&_event.block))
                {
                    if let Ok(mut count) = committed_blocks_for_handler.lock() {
                        *count = count.saturating_add(1);
                    }
                    println!("[hotstuff_use_case_demo] block committed");
                }
            })
            .build()
            .start();

        replicas.push(replica);
        println!("[hotstuff_use_case_demo] 已启动副本 {index}");
    }

    let http_addr: SocketAddr = std::env::var("HOTSTUFF_DEMO_HTTP_ADDR")
        .unwrap_or_else(|_| DEFAULT_HTTP_ADDR.to_string())
        .parse()?;
    let _http_server = start_http_server(
        http_addr,
        Arc::clone(
            request_queues
                .first()
                .ok_or("missing leader request queue")?,
        ),
    )?;

    let place_command = PlaceSpotOrderPipelineV2Cmd {
        party_id: example_core_use_case::PartyId::new("buyer").expect("valid static party id"),
        order_id: 1,
        symbol: Symbol::new(1, Coin::BTC, Coin::USDT),
        side: OrderSide::Buy,
        price: Decimal::from(100),
        size: Decimal::from(2),
        order_type: OrderType::Limit { tif: OrderTif::Gtc },
        relation: OrderGroupRelation::Standalone,
        cloid: Some(common_entity::Cloid::parse(
            "0x00000000000000000000000000000001",
        )?),
        fee_bps: 10,
    };
    let cancel_command = CancelSpotOrderFsmV3Cmd {
        order_id: OrderId::cloid("0x00000000000000000000000000000001")?,
    };
    request_queues
        .first()
        .ok_or("missing leader request queue")?
        .lock()
        .map_err(|_| "leader request queue poisoned")?
        .extend([
            SpotBlockCommandV2::Place(place_command),
            SpotBlockCommandV2::Cancel(cancel_command),
        ]);
    println!("[hotstuff_use_case_demo] 已向 leader 队列提交 V3 place/cancel");

    let start = Instant::now();
    let mut final_value = None;
    for attempt in 1..=80 {
        std::thread::sleep(Duration::from_millis(250));
        let place_results = replicas
            .iter()
            .map(|replica| {
                let snapshot = replica.block_tree_camera().snapshot();
                get_from_snapshot(&snapshot, PLACE_RESULT_KEY)
            })
            .collect::<Vec<_>>();
        let cancel_results = replicas
            .iter()
            .map(|replica| {
                let snapshot = replica.block_tree_camera().snapshot();
                get_from_snapshot(&snapshot, CANCEL_RESULT_KEY)
            })
            .collect::<Vec<_>>();
        let state_roots = replicas
            .iter()
            .filter_map(|replica| {
                let snapshot = replica.block_tree_camera().snapshot();
                get_from_snapshot(&snapshot, CANONICAL_STATE_KEY)
                    .and_then(|bytes| decode_build_block_state(&bytes).ok())
                    .and_then(|state| state_root(&state).ok())
            })
            .collect::<Vec<_>>();
        let place_first = place_results.first().cloned().flatten();
        let cancel_first = cancel_results.first().cloned().flatten();
        if place_first.is_some()
            && cancel_first.is_some()
            && place_results.iter().all(|result| *result == place_first)
            && cancel_results.iter().all(|result| *result == cancel_first)
            && state_roots.len() == NODE_COUNT
            && state_roots
                .iter()
                .all(|root| Some(root) == state_roots.first())
        {
            final_value = place_first;
            println!("[hotstuff_use_case_demo] 所有节点 committed app state 已一致");
            break;
        }

        if attempt % 8 == 0 {
            println!("[hotstuff_use_case_demo] 等待 committed app state，attempt={attempt}");
        }
    }

    let Some(value) = final_value else {
        return Err("30 秒内未查询到 committed place/cancel 执行摘要".into());
    };
    let place_summary: serde_json::Value = serde_json::from_slice(&value)?;
    let cancel_value = replicas
        .first()
        .and_then(|replica| {
            let snapshot = replica.block_tree_camera().snapshot();
            get_from_snapshot(&snapshot, CANCEL_RESULT_KEY)
        })
        .ok_or("committed cancel execution summary missing")?;
    let cancel_summary: serde_json::Value = serde_json::from_slice(&cancel_value)?;
    let inserted_count = *inserted_payload_blocks
        .lock()
        .map_err(|_| "insert count poisoned")?;
    let committed_count = *committed_blocks
        .lock()
        .map_err(|_| "commit count poisoned")?;
    if inserted_count == 0 {
        return Err("未观察到非空 payload block inserted event".into());
    }
    if committed_count == 0 {
        return Err("未观察到 block committed event".into());
    }

    println!(
        "[hotstuff_use_case_demo] committed app state 查询成功: place={}, cancel={}",
        serde_json::to_string(&place_summary)?,
        serde_json::to_string(&cancel_summary)?
    );
    println!(
        "[hotstuff_use_case_demo] 成功完成，请求出块并提交，耗时 {:?}",
        start.elapsed()
    );

    Ok(())
}
