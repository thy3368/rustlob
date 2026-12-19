use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use common_entity::ReplayableEntityChanged;
use ed25519_dalek::{SigningKey, VerifyingKey};
use example_core_use_case::BalanceV2;
use example_outbound_adapter::database::{
    State4BuildBlock, decode_build_block_state, encode_build_block_state,
};
use hotstuff_rs::app::{
    App, ProduceBlockRequest, ProduceBlockResponse, ValidateBlockRequest, ValidateBlockResponse,
};
use hotstuff_rs::block_tree::accessors::public::BlockTreeSnapshot;
use hotstuff_rs::block_tree::pluggables::{KVGet, KVStore, WriteBatch};
use hotstuff_rs::replica::Configuration;
use hotstuff_rs::types::crypto_primitives::{CryptoHasher, Digest};
use hotstuff_rs::types::data_types::{
    BufferSize, ChainID, CryptoHash, Data, Datum, EpochLength, Power,
};
use hotstuff_rs::types::update_sets::AppStateUpdates;
use hotstuff_rs::types::validator_set::{ValidatorSet, ValidatorSetState};
use serde::{Deserialize, Serialize};
use use_case_executor::trading::spot::v3::build_spot_block_executor_v3::{
    SpotBlockCmds, SpotBlockCommandExecutionV3, SpotBlockCommandV2, build_block_spot_v3,
};

pub type DemoResult<T> = Result<T, Box<dyn std::error::Error>>;
pub const NODE_COUNT: usize = 4;
pub const PLACE_RESULT_KEY: &[u8] = b"spot-block:place";
pub const CANCEL_RESULT_KEY: &[u8] = b"spot-block:cancel";
pub const CANONICAL_STATE_KEY: &[u8] = b"spot-block:state:v1";

/// 由 canonical 快照编码和固定域标识计算的业务状态承诺。
///
/// 状态根覆盖快照中所有会影响后续命令执行的余额、冻结资金、订单簿、订单、成交、
/// 成交编号和手续费配置。 它用于独立验证提案，不替代 HotStuff 的安全锁、QC 门槛或三链提交规则。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct StateRoot(pub [u8; 32]);

/// V2 区块载荷同时承诺命令、父状态和执行后的完整业务状态。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SpotBlockPayloadV2 {
    pub version: u16,
    pub parent_state_root: StateRoot,
    pub commands: SpotBlockCmds,
    pub state_root: StateRoot,
}

pub const PAYLOAD_VERSION: u16 = 2;
const STATE_ROOT_DOMAIN: &[u8] = b"rustlob/spot-state-root/v1\0";

pub fn state_root(state: &State4BuildBlock) -> Result<StateRoot, String> {
    let canonical = encode_build_block_state(state).map_err(|error| error.to_string())?;
    let mut hasher = CryptoHasher::new();
    hasher.update(STATE_ROOT_DOMAIN);
    hasher.update(&canonical);
    Ok(StateRoot(hasher.finalize().into()))
}

fn state_root_from_bytes(bytes: &[u8]) -> Result<StateRoot, String> {
    let state = decode_build_block_state(bytes).map_err(|error| error.to_string())?;
    state_root(&state)
}

#[derive(Clone)]
pub struct MemDB(Arc<Mutex<HashMap<Vec<u8>, Vec<u8>>>>);

impl MemDB {
    pub fn new() -> Self {
        Self(Arc::new(Mutex::new(HashMap::new())))
    }
}

impl Default for MemDB {
    fn default() -> Self {
        Self::new()
    }
}

impl KVStore for MemDB {
    type WriteBatch = MemWriteBatch;
    type Snapshot<'a> = MemDBSnapshot<'a>;

    fn write(&mut self, wb: Self::WriteBatch) {
        if let Ok(mut map) = self.0.lock() {
            for (key, value) in wb.insertions {
                map.insert(key, value);
            }
            for key in wb.deletions {
                map.remove(&key);
            }
        }
    }

    fn clear(&mut self) {
        if let Ok(mut map) = self.0.lock() {
            map.clear();
        }
    }

    fn snapshot(&self) -> MemDBSnapshot<'_> {
        MemDBSnapshot(lock_or_recover(&self.0))
    }
}

impl KVGet for MemDB {
    fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.0.lock().ok().and_then(|map| map.get(key).cloned())
    }
}

pub struct MemWriteBatch {
    insertions: HashMap<Vec<u8>, Vec<u8>>,
    deletions: HashSet<Vec<u8>>,
}

impl WriteBatch for MemWriteBatch {
    fn new() -> Self {
        Self {
            insertions: HashMap::new(),
            deletions: HashSet::new(),
        }
    }
    fn set(&mut self, key: &[u8], value: &[u8]) {
        let _ = self.deletions.remove(key);
        self.insertions.insert(key.to_vec(), value.to_vec());
    }
    fn delete(&mut self, key: &[u8]) {
        let _ = self.insertions.remove(key);
        self.deletions.insert(key.to_vec());
    }
}

pub struct MemDBSnapshot<'a>(MutexGuard<'a, HashMap<Vec<u8>, Vec<u8>>>);
impl KVGet for MemDBSnapshot<'_> {
    fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.0.get(key).cloned()
    }
}

#[derive(Debug, Serialize)]
struct SpotBlockExecutionSummary {
    status: &'static str,
    item_count: usize,
    applied_count: usize,
    rejected_count: usize,
    replayable_event_count: usize,
}

#[derive(Clone)]
pub struct SpotOrderApp {
    request_queue: Arc<Mutex<Vec<SpotBlockCommandV2>>>,
    health: Arc<Mutex<NodeHealth>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NodeHealth {
    Healthy,
    /// 本地状态无法匹配已认证父区块时停止业务和共识参与。
    Quarantined {
        reason: QuarantineReason,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum QuarantineReason {
    /// 本地父状态根与父区块载荷承诺不符。
    LocalStateRootMismatch,
    /// 本地规范快照无法解码或恢复。
    CanonicalStateCorrupted,
    /// 已提交状态与已认证区块承诺不符。
    CommittedStateMismatch,
}

impl SpotOrderApp {
    pub fn new(request_queue: Arc<Mutex<Vec<SpotBlockCommandV2>>>) -> Self {
        Self {
            request_queue,
            health: Arc::new(Mutex::new(NodeHealth::Healthy)),
        }
    }

    pub fn with_health(
        request_queue: Arc<Mutex<Vec<SpotBlockCommandV2>>>,
        health: Arc<Mutex<NodeHealth>>,
    ) -> Self {
        Self {
            request_queue,
            health,
        }
    }

    fn quarantine(&self, reason: QuarantineReason) {
        if let Ok(mut health) = self.health.lock() {
            if *health == NodeHealth::Healthy {
                if std::env::var("HOTSTUFF_DEMO_TRACE_CONSENSUS").is_ok_and(|value| value == "1") {
                    eprintln!("[hotstuff_use_case_demo] node quarantined: {reason:?}");
                }
                *health = NodeHealth::Quarantined { reason };
            }
        }
    }
    pub fn initial_app_state() -> AppStateUpdates {
        let mut updates = AppStateUpdates::new();
        let state = initial_build_block_state();
        updates.insert(
            CANONICAL_STATE_KEY.to_vec(),
            encode_build_block_state(&state).expect("demo initial state must be encodable"),
        );
        updates
    }

    fn execute(
        command: &SpotBlockCmds,
        parent_state: &[u8],
    ) -> Result<Option<AppStateUpdates>, ()> {
        if command.items.is_empty() {
            return Ok(None);
        }
        let mut state = decode_build_block_state(parent_state).map_err(|_| ())?;
        let arena = common_entity::Bump::new();
        let result = build_block_spot_v3(&arena, &command.items, &mut state).map_err(|_| ())?;
        let applied_count = result
            .command_results
            .iter()
            .filter(|item| match item {
                SpotBlockCommandExecutionV3::Place { result, .. } => result.is_ok(),
                SpotBlockCommandExecutionV3::Cancel { result, .. } => result.is_ok(),
            })
            .count();
        let summary = SpotBlockExecutionSummary {
            status: "executed",
            item_count: result.command_results.len(),
            applied_count,
            rejected_count: result.command_results.len() - applied_count,
            replayable_event_count: result.replayable_events().len(),
        };
        let value = serde_json::to_vec(&summary).map_err(|_| ())?;
        let mut updates = AppStateUpdates::new();
        updates.insert(
            CANONICAL_STATE_KEY.to_vec(),
            encode_build_block_state(&state).map_err(|_| ())?,
        );
        if command
            .items
            .iter()
            .any(|item| matches!(item.payload(), SpotBlockCommandV2::Place(_)))
        {
            updates.insert(PLACE_RESULT_KEY.to_vec(), value.clone());
        }
        if command
            .items
            .iter()
            .any(|item| matches!(item.payload(), SpotBlockCommandV2::Cancel(_)))
        {
            updates.insert(CANCEL_RESULT_KEY.to_vec(), value);
        }
        Ok(Some(updates))
    }

    fn validate_payload(
        &self,
        request: &ValidateBlockRequest<MemDB>,
    ) -> Result<Option<AppStateUpdates>, ()> {
        if !self.is_healthy() {
            return Err(());
        }
        let block = request.proposed_block();
        if block.data_hash != data_hash(&block.data) || block.data.vec().len() != 1 {
            return Err(());
        }
        let payload = decode_payload(&block.data).map_err(|_| ())?;
        if payload.version != PAYLOAD_VERSION {
            return Err(());
        }
        let parent_payload = if block.justify.is_genesis_pc() {
            None
        } else {
            let parent_hash = block.justify.block;
            let datum = request
                .block_tree()
                .block_datum(&parent_hash, 0)
                .ok_or(())?;
            Some(serde_json::from_slice::<SpotBlockPayloadV2>(datum.bytes()).map_err(|_| ())?)
        };
        let parent_state = request
            .block_tree()
            .app_state(CANONICAL_STATE_KEY)
            .ok_or(())?;
        let trusted_parent_root = match parent_payload.as_ref() {
            Some(parent) if parent.version == PAYLOAD_VERSION => parent.state_root,
            Some(_) => return Err(()),
            None => state_root(&initial_build_block_state()).map_err(|_| ())?,
        };
        let local_parent_root = match state_root_from_bytes(&parent_state) {
            Ok(root) => root,
            Err(_) => {
                self.quarantine(QuarantineReason::CanonicalStateCorrupted);
                return Err(());
            }
        };
        if local_parent_root != trusted_parent_root {
            if std::env::var("HOTSTUFF_DEMO_TRACE_CONSENSUS").is_ok_and(|value| value == "1") {
                eprintln!(
                    "[hotstuff_use_case_demo] parent state root mismatch local={local_parent_root:?} trusted={trusted_parent_root:?}"
                );
            }
            self.quarantine(QuarantineReason::LocalStateRootMismatch);
            return Err(());
        }
        verify_payload_transition(&payload, trusted_parent_root, &parent_state)
    }
}

fn verify_payload_transition(
    payload: &SpotBlockPayloadV2,
    trusted_parent_root: StateRoot,
    parent_state: &[u8],
) -> Result<Option<AppStateUpdates>, ()> {
    if payload.version != PAYLOAD_VERSION || payload.parent_state_root != trusted_parent_root {
        return Err(());
    }
    let updates = SpotOrderApp::execute(&payload.commands, parent_state).map_err(|_| ())?;
    let resulting_state = updates
        .as_ref()
        .and_then(|updates| updates.get_insert(&CANONICAL_STATE_KEY.to_vec()).cloned())
        .unwrap_or_else(|| parent_state.to_vec());
    if state_root_from_bytes(&resulting_state).map_err(|_| ())? != payload.state_root {
        return Err(());
    }
    Ok(updates)
}

fn initial_build_block_state() -> State4BuildBlock {
    use base_types_v2::{Coin, Symbol};
    use lob_repo_v2::imp::lob_btree::LocalLobBtree;

    let symbol = Symbol::new(1, Coin::BTC, Coin::USDT);
    let buyer = common_entity::stable_string_entity_id("buyer");
    let party_id = example_core_use_case::PartyId::new("buyer").expect("valid static party id");
    State4BuildBlock {
        next_trade_id: 1,
        maker_fee_bps: 5,
        taker_fee_bps: 10,
        spot_symbol_lob: [(symbol, LocalLobBtree::new(symbol))].into(),
        user_symbol_quote_balance: [(
            (party_id.clone(), symbol),
            BalanceV2::new(party_id.clone(), buyer, 2, 100_000, 0, 0, 0),
        )]
        .into(),
        user_symbol_base_balance: [(
            (party_id.clone(), symbol),
            BalanceV2::new(party_id, buyer, 0, 10, 0, 0, 0),
        )]
        .into(),
        user_symbol_trades: Default::default(),
        user_symbol_orders: Default::default(),
    }
}

impl App<MemDB> for SpotOrderApp {
    fn produce_block(&mut self, request: ProduceBlockRequest<MemDB>) -> ProduceBlockResponse {
        let block_sequence = request
            .parent_block()
            .and_then(|parent| request.block_tree().block_height(&parent).ok().flatten())
            .map_or(Some(1), |height| height.int().checked_add(2));
        let commands = self
            .request_queue
            .lock()
            .map(|queue| queue.clone())
            .unwrap_or_default();
        let command =
            block_sequence.and_then(|sequence| presequence_commands(sequence, &commands).ok());
        let parent_state = request.block_tree().app_state(CANONICAL_STATE_KEY);
        let command = command.unwrap_or(SpotBlockCmds { items: Vec::new() });
        let parent_state = parent_state.or_else(|| {
            Self::initial_app_state()
                .get_insert(&CANONICAL_STATE_KEY.to_vec())
                .cloned()
        });
        let (parent_root, execution, state_root) = match parent_state
            .as_deref()
            .and_then(|bytes| state_root_from_bytes(bytes).ok().map(|root| (bytes, root)))
        {
            Some((bytes, root)) => {
                let trusted = match request.parent_block() {
                    None => state_root(&initial_build_block_state()).ok(),
                    Some(parent) => match request.block_tree().block_datum(&parent, 0) {
                        Some(datum) => {
                            match serde_json::from_slice::<SpotBlockPayloadV2>(datum.bytes()) {
                                Ok(payload) if payload.version == PAYLOAD_VERSION => {
                                    Some(payload.state_root)
                                }
                                Ok(payload) => {
                                    if std::env::var("HOTSTUFF_DEMO_TRACE_CONSENSUS")
                                        .is_ok_and(|value| value == "1")
                                    {
                                        eprintln!(
                                            "[hotstuff_use_case_demo] parent payload version {}",
                                            payload.version
                                        );
                                    }
                                    None
                                }
                                Err(error) => {
                                    if std::env::var("HOTSTUFF_DEMO_TRACE_CONSENSUS")
                                        .is_ok_and(|value| value == "1")
                                    {
                                        eprintln!(
                                            "[hotstuff_use_case_demo] cannot decode parent V2 payload: {error}"
                                        );
                                    }
                                    None
                                }
                            }
                        }
                        None => None,
                    },
                };
                if trusted != Some(root) {
                    if std::env::var("HOTSTUFF_DEMO_TRACE_CONSENSUS")
                        .is_ok_and(|value| value == "1")
                    {
                        eprintln!(
                            "[hotstuff_use_case_demo] producer parent root mismatch local={root:?} trusted={trusted:?} state_bytes={}",
                            bytes.len()
                        );
                    }
                    self.quarantine(QuarantineReason::LocalStateRootMismatch);
                }
                let updates = if self.is_healthy() && trusted == Some(root) {
                    Self::execute(&command, bytes).ok().flatten()
                } else {
                    None
                };
                let resulting = updates
                    .as_ref()
                    .and_then(|u| {
                        u.get_insert(&CANONICAL_STATE_KEY.to_vec())
                            .map(Vec::as_slice)
                    })
                    .unwrap_or(bytes);
                let resulting_root = state_root_from_bytes(resulting).unwrap_or(root);
                (trusted.unwrap_or(root), updates, resulting_root)
            }
            None => {
                self.quarantine(QuarantineReason::CanonicalStateCorrupted);
                let root = state_root(&initial_build_block_state()).unwrap_or(StateRoot([0; 32]));
                (root, None, root)
            }
        };
        if !command.items.is_empty() {
            if let Ok(mut queue) = self.request_queue.lock() {
                queue.drain(..commands.len());
            }
        }
        let data = encode_payload(&SpotBlockPayloadV2 {
            version: PAYLOAD_VERSION,
            parent_state_root: parent_root,
            commands: command,
            state_root,
        })
        .unwrap_or_else(|_| Data::new(Vec::new()));
        ProduceBlockResponse {
            data_hash: data_hash(&data),
            data,
            app_state_updates: execution,
            validator_set_updates: None,
        }
    }

    fn validate_block(&mut self, request: ValidateBlockRequest<MemDB>) -> ValidateBlockResponse {
        self.validate_block_for_sync(request)
    }

    fn validate_block_for_sync(
        &mut self,
        request: ValidateBlockRequest<MemDB>,
    ) -> ValidateBlockResponse {
        let Ok(app_state_updates) = self.validate_payload(&request) else {
            return ValidateBlockResponse::Invalid;
        };
        ValidateBlockResponse::Valid {
            app_state_updates,
            validator_set_updates: None,
        }
    }
}

impl SpotOrderApp {
    pub fn health(&self) -> Arc<Mutex<NodeHealth>> {
        Arc::clone(&self.health)
    }
    fn is_healthy(&self) -> bool {
        self.health
            .lock()
            .map(|h| *h == NodeHealth::Healthy)
            .unwrap_or(false)
    }
}

pub fn presequence_commands(
    block_sequence: u64,
    commands: &[SpotBlockCommandV2],
) -> Result<SpotBlockCmds, &'static str> {
    if commands.len() > u32::MAX as usize || block_sequence > u32::MAX as u64 {
        return Err("spot block sequence or item count overflows deterministic LSN layout");
    }
    let prefix = block_sequence
        .checked_shl(32)
        .ok_or("spot block sequence shift overflows")?;
    let mut items = Vec::with_capacity(commands.len());
    for (index, command) in commands.iter().cloned().enumerate() {
        let ordinal = u64::try_from(index)
            .ok()
            .and_then(|value| value.checked_add(1))
            .ok_or("spot block item index overflows")?;
        let lsn = prefix
            .checked_add(ordinal)
            .ok_or("spot block LSN overflows")?;
        let user = common_entity::PartyId::new("buyer").map_err(|_| "invalid buyer")?;
        items.push(common_entity::LogEntrySequencer::from_metadata_with_topic(
            0, 0, lsn, lsn, ordinal, user, command,
        ));
    }
    Ok(SpotBlockCmds { items })
}

pub fn encode_requests(command: &SpotBlockCmds) -> Result<Data, serde_json::Error> {
    Ok(Data::new(vec![Datum::new(serde_json::to_vec(command)?)]))
}
pub fn encode_payload(payload: &SpotBlockPayloadV2) -> Result<Data, serde_json::Error> {
    Ok(Data::new(vec![Datum::new(serde_json::to_vec(payload)?)]))
}
pub fn decode_payload(data: &Data) -> Result<SpotBlockPayloadV2, serde_json::Error> {
    if data.vec().len() != 1 {
        return Err(<serde_json::Error as serde::de::Error>::custom(
            "V2 payload must contain exactly one datum",
        ));
    }
    serde_json::from_slice(data.vec()[0].bytes())
}
pub fn decode_requests(data: &Data) -> Result<SpotBlockCmds, serde_json::Error> {
    let Some(datum) = data.vec().first() else {
        return Ok(SpotBlockCmds { items: Vec::new() });
    };
    serde_json::from_slice(datum.bytes())
}
fn data_hash(data: &Data) -> CryptoHash {
    let mut hasher = CryptoHasher::new();
    for datum in data.iter() {
        hasher.update(datum.bytes());
    }
    CryptoHash::new(hasher.finalize().into())
}
pub fn get_from_snapshot<S: KVGet>(snapshot: &BlockTreeSnapshot<S>, key: &[u8]) -> Option<Vec<u8>> {
    snapshot.committed_app_state(key)
}
pub fn lock_or_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
pub fn demo_replica_configuration(signing_key: SigningKey) -> Configuration {
    Configuration::builder()
        .me(signing_key)
        .chain_id(ChainID::new(7))
        .block_sync_request_limit(10)
        .block_sync_server_advertise_time(Duration::from_secs(10))
        .block_sync_response_timeout(Duration::from_secs(3))
        .block_sync_blacklist_expiry_time(Duration::from_secs(10))
        .block_sync_trigger_min_view_difference(2)
        .block_sync_trigger_timeout(Duration::from_secs(60))
        .progress_msg_buffer_capacity(BufferSize::new(1024))
        .epoch_length(EpochLength::new(50))
        .max_view_time(Duration::from_millis(1500))
        .log_events(std::env::var("HOTSTUFF_DEMO_LOG_EVENTS").is_ok_and(|value| value == "1"))
        .build()
}
pub fn demo_validator_set_state(verifying_keys: &[VerifyingKey]) -> ValidatorSetState {
    let mut set = ValidatorSet::new();
    for key in verifying_keys {
        set.put(key, Power::new(1));
    }
    ValidatorSetState::new(set.clone(), set, None, true)
}
pub fn deterministic_signing_keys() -> Vec<SigningKey> {
    (1..=NODE_COUNT)
        .map(|seed| SigningKey::from_bytes(&[seed as u8; 32]))
        .collect()
}

#[cfg(test)]
mod tests {
    use base_types_v2::{Coin, Symbol};
    use example_core_use_case::entity::common::identifiers::OrderId;
    use example_core_use_case::{
        CancelSpotOrderFsmV3Cmd, OrderGroupRelation, OrderSide, OrderTif, OrderType,
        PlaceSpotOrderPipelineV2Cmd, SpotOrderStatus,
    };
    use rust_decimal::Decimal;

    use super::*;

    #[test]
    fn deterministic_lsn_and_json_round_trip() {
        let command = presequence_commands(
            7,
            &[SpotBlockCommandV2::Cancel(CancelSpotOrderFsmV3Cmd {
                order_id: OrderId::Oid(1),
            })],
        )
        .expect("sequence must fit");
        assert_eq!(command.items[0].lsn(), (7_u64 << 32) | 1);
        let decoded = decode_requests(&encode_requests(&command).expect("encode must work"))
            .expect("decode must work");
        assert_eq!(decoded, command);
    }

    #[test]
    fn place_then_cancel_uses_the_previous_canonical_state() {
        let initial = SpotOrderApp::initial_app_state();
        let initial_bytes = initial
            .get_insert(&CANONICAL_STATE_KEY.to_vec())
            .expect("initial canonical state");
        let symbol = Symbol::new(1, Coin::BTC, Coin::USDT);
        let place = SpotBlockCommandV2::Place(PlaceSpotOrderPipelineV2Cmd {
            party_id: example_core_use_case::PartyId::new("buyer").expect("valid static party id"),
            order_id: 1,
            symbol,
            side: OrderSide::Buy,
            price: Decimal::from(100),
            size: Decimal::ONE,
            order_type: OrderType::Limit { tif: OrderTif::Gtc },
            relation: OrderGroupRelation::Standalone,
            cloid: Some(
                example_core_use_case::Cloid::parse("0x00000000000000000000000000000001").unwrap(),
            ),
            fee_bps: 10,
        });
        let place_block = presequence_commands(1, &[place]).unwrap();
        let place_updates = SpotOrderApp::execute(&place_block, initial_bytes)
            .unwrap()
            .expect("place updates");
        let placed_bytes = place_updates
            .get_insert(&CANONICAL_STATE_KEY.to_vec())
            .expect("placed canonical state");
        let placed = decode_build_block_state(placed_bytes).unwrap();
        assert_eq!(
            placed.user_symbol_orders[&(
                example_core_use_case::PartyId::new("buyer").expect("valid static party id"),
                symbol
            )]
                .len(),
            1
        );

        let cancel = SpotBlockCommandV2::Cancel(CancelSpotOrderFsmV3Cmd {
            order_id: OrderId::cloid("0x00000000000000000000000000000001").unwrap(),
        });
        let cancel_block = presequence_commands(2, &[cancel]).unwrap();
        let cancel_updates = SpotOrderApp::execute(&cancel_block, placed_bytes)
            .unwrap()
            .expect("cancel updates");
        let cancelled = decode_build_block_state(
            cancel_updates
                .get_insert(&CANONICAL_STATE_KEY.to_vec())
                .expect("cancelled canonical state"),
        )
        .unwrap();
        assert_eq!(
            cancelled.user_symbol_orders[&(
                example_core_use_case::PartyId::new("buyer").expect("valid static party id"),
                symbol
            )][0]
                .order_base()
                .status,
            SpotOrderStatus::Canceled
        );
        assert!(
            place_updates
                .get_insert(&PLACE_RESULT_KEY.to_vec())
                .is_some()
        );
        assert!(
            cancel_updates
                .get_insert(&CANCEL_RESULT_KEY.to_vec())
                .is_some()
        );
    }

    #[test]
    fn canonical_state_root_is_deterministic_and_snapshot_round_trips() {
        let state = initial_build_block_state();
        let first = state_root(&state).unwrap();
        let encoded = encode_build_block_state(&state).unwrap();
        let restored = decode_build_block_state(&encoded).unwrap();
        assert_eq!(first, state_root(&restored).unwrap());
        assert_eq!(first, state_root(&state).unwrap());
    }

    #[test]
    fn state_root_commits_fee_configuration_and_balances() {
        let state = initial_build_block_state();
        let root = state_root(&state).unwrap();
        let mut changed_fee =
            decode_build_block_state(&encode_build_block_state(&state).unwrap()).unwrap();
        changed_fee.maker_fee_bps += 1;
        assert_ne!(root, state_root(&changed_fee).unwrap());
        let mut changed_balance =
            decode_build_block_state(&encode_build_block_state(&state).unwrap()).unwrap();
        let balance = changed_balance
            .user_symbol_quote_balance
            .values_mut()
            .next()
            .unwrap();
        *balance = BalanceV2::new(
            balance.party_id().clone(),
            balance.account_id(),
            balance.coin_idx(),
            balance.available() + rust_decimal::Decimal::ONE,
            balance.frozen(),
            balance.version(),
            balance.created_at(),
        );
        assert_ne!(root, state_root(&changed_balance).unwrap());
    }

    #[test]
    fn empty_v2_payload_keeps_parent_root_and_rejects_extra_data_segments() {
        let root = state_root(&initial_build_block_state()).unwrap();
        let payload = SpotBlockPayloadV2 {
            version: PAYLOAD_VERSION,
            parent_state_root: root,
            commands: SpotBlockCmds { items: Vec::new() },
            state_root: root,
        };
        let encoded = encode_payload(&payload).unwrap();
        assert_eq!(decode_payload(&encoded).unwrap(), payload);
        assert!(
            verify_payload_transition(
                &payload,
                root,
                &encode_build_block_state(&initial_build_block_state()).unwrap()
            )
            .is_ok()
        );
        let extra = Data::new(vec![
            encoded.vec()[0].clone(),
            Datum::new(b"unexpected".to_vec()),
        ]);
        assert!(decode_payload(&extra).is_err());
        let mut forged = payload;
        forged.state_root.0[0] ^= 1;
        assert_ne!(forged.state_root, root);
        let parent_bytes = encode_build_block_state(&initial_build_block_state()).unwrap();
        assert!(verify_payload_transition(&forged, root, &parent_bytes).is_err());
        let mut wrong_parent = forged.clone();
        wrong_parent.state_root = root;
        wrong_parent.parent_state_root = StateRoot([9; 32]);
        assert!(verify_payload_transition(&wrong_parent, root, &parent_bytes).is_err());
        let mut wrong_version = forged;
        wrong_version.state_root = root;
        wrong_version.version += 1;
        assert!(verify_payload_transition(&wrong_version, root, &parent_bytes).is_err());
    }

    #[test]
    fn quarantined_node_stays_quarantined_and_is_not_healthy() {
        let app = SpotOrderApp::new(Arc::new(Mutex::new(Vec::new())));
        assert!(app.is_healthy());
        app.quarantine(QuarantineReason::LocalStateRootMismatch);
        assert!(!app.is_healthy());
        app.quarantine(QuarantineReason::CanonicalStateCorrupted);
        assert_eq!(
            *app.health().lock().unwrap(),
            NodeHealth::Quarantined {
                reason: QuarantineReason::LocalStateRootMismatch
            }
        );
    }
}
