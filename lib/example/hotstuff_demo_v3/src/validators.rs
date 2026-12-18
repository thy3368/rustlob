use std::collections::HashSet;

use example_core_use_case::BalanceV2;
use example_outbound_adapter::database::{
    State4BuildBlock, decode_build_block_state, encode_build_block_state,
};
use hotstuff_demo_v3::CommandResultRef;
use hotstuff_rs::app::{
    App, ProduceBlockRequest, ProduceBlockResponse, ValidateBlockRequest, ValidateBlockResponse,
};
use hotstuff_rs::block_tree::accessors::public::BlockTreeCamera;
use hotstuff_rs::events::{CommitBlockEvent, StartViewEvent};
use hotstuff_rs::networking::network::Network;
use hotstuff_rs::replica::{Configuration, Replica, ReplicaSpec};
use hotstuff_rs::types::crypto_primitives::{CryptoHasher, Digest};
use hotstuff_rs::types::data_types::{CryptoHash, Data, Datum};
use hotstuff_rs::types::update_sets::AppStateUpdates;
use serde::{Deserialize, Serialize};
use use_case_executor::trading::spot::v3::build_spot_block_executor_v3::{
    SpotBlockCommandExecutionV3, SpotBlockCommandV2, build_block_spot_v3,
};

use crate::cluster::InProcessLeaderTransport;
use crate::storage::Store;
use crate::{Command, CommittedReceipt};
const STATE: &[u8] = b"spot";
fn receipt_key(id: &str) -> Vec<u8> {
    [b"receipt/".as_slice(), id.as_bytes()].concat()
}

pub fn start(
    index: usize,
    store: Store,
    network: impl Network + 'static,
    config: Configuration,
    transport: InProcessLeaderTransport,
) -> Replica<Store> {
    let camera = BlockTreeCamera::new(store.clone());
    let views = transport.clone();
    ReplicaSpec::builder()
        .app(Validator {
            index,
            transport: transport.clone(),
        })
        .network(network)
        .kv_store(store)
        .configuration(config)
        .on_start_view(move |event: &StartViewEvent| views.advance(event.view.int()))
        .on_commit_block(move |event: &CommitBlockEvent| {
            let snapshot = camera.snapshot();
            let Some(datum) = snapshot.block_datum(&event.block, 0) else {
                return;
            };
            let Ok(payload) = decode::<Payload>(datum.bytes()) else {
                return;
            };
            for cmd in payload.commands {
                let bytes = snapshot.committed_app_state(&receipt_key(&cmd.request_id));
                let receipt = decode_receipt(&cmd.request_id, bytes.as_deref());
                transport.committed(&cmd.request_id, receipt);
            }
        })
        .build()
        .start()
}
pub fn genesis() -> crate::Result<AppStateUpdates> {
    use base_types_v2::{Coin, Symbol};
    use lob_repo_v2::imp::lob_btree::LocalLobBtree;

    let symbol = Symbol::new(1, Coin::BTC, Coin::USDT);
    let buyer = common_entity::stable_string_entity_id("buyer");
    let party_id = example_core_use_case::PartyId::new("buyer").map_err(|_| "invalid party")?;
    let state = State4BuildBlock {
        next_trade_id: 1,
        maker_fee_bps: 5,
        taker_fee_bps: 10,
        spot_symbol_lob: [(symbol, LocalLobBtree::new(symbol))].into(),
        user_symbol_quote_balance: [(
            (party_id, symbol),
            BalanceV2::new(party_id, buyer, 2, 100_000, 0, 0, 0),
        )]
        .into(),
        user_symbol_base_balance: [(
            (party_id, symbol),
            BalanceV2::new(party_id, buyer, 0, 10, 0, 0, 0),
        )]
        .into(),
        user_symbol_trades: Default::default(),
        user_symbol_orders: Default::default(),
    };
    let mut updates = AppStateUpdates::new();
    updates.insert(
        STATE.to_vec(),
        encode_build_block_state(&state).map_err(|e| e.to_string())?,
    );
    Ok(updates)
}

struct Validator {
    index: usize,
    transport: InProcessLeaderTransport,
}
#[derive(Serialize, Deserialize)]
struct Payload {
    commands: Vec<Command>,
    state_root: [u8; 32],
}

fn entries(
    height: u64,
    commands: &[Command],
) -> crate::Result<Vec<common_entity::LogEntry<SpotBlockCommandV2>>> {
    // LSN 高 32 位为从 1 开始的块序号，低 32 位为块内序号。
    let sequence = u32::try_from(height)?
        .checked_add(1)
        .ok_or("height overflow")?;
    let user = common_entity::PartyId::new("buyer").map_err(|_| "invalid buyer")?;
    let mut entries = Vec::with_capacity(commands.len());
    for (index, cmd) in commands.iter().enumerate() {
        let ordinal = u64::from(u32::try_from(
            index.checked_add(1).ok_or("ordinal overflow")?,
        )?);
        let lsn = (u64::from(sequence) << 32) | ordinal;
        entries.push(common_entity::LogEntrySequencer::from_metadata_with_topic(
            0,
            0,
            lsn,
            lsn,
            ordinal,
            user,
            cmd.command.clone(),
        ));
    }
    Ok(entries)
}

fn execute(
    parent: &[u8],
    height: u64,
    commands: &[Command],
) -> crate::Result<([u8; 32], Option<AppStateUpdates>)> {
    if commands.is_empty() {
        return Ok((CryptoHasher::digest(parent).into(), None));
    }
    let mut state = decode_build_block_state(parent).map_err(|e| e.to_string())?;
    let entries = entries(height, commands)?;
    let arena = common_entity::Bump::new();
    let execution = build_block_spot_v3(&arena, &entries, &mut state)?;
    if execution.command_results.len() != commands.len() {
        return Err("command result count mismatch".into());
    }
    let mut updates = AppStateUpdates::new();
    for ((cmd, entry), outcome) in commands
        .iter()
        .zip(&entries)
        .zip(&execution.command_results)
    {
        let result = match (&cmd.command, outcome) {
            (
                SpotBlockCommandV2::Place(input),
                SpotBlockCommandExecutionV3::Place { command, result },
            ) if command.lsn() == entry.lsn() && command.payload() == input => {
                CommandResultRef::Place(result)
            }
            (
                SpotBlockCommandV2::Cancel(input),
                SpotBlockCommandExecutionV3::Cancel { command, result },
            ) if command.lsn() == entry.lsn() && command.payload() == input => {
                CommandResultRef::Cancel(result)
            }
            _ => return Err("command result mismatch".into()),
        };
        let receipt = CommittedReceipt {
            request_id: cmd.request_id.clone(),
            height,
            result,
        };
        updates.insert(receipt_key(&cmd.request_id), serde_json::to_vec(&receipt)?);
    }
    let bytes = encode_build_block_state(&state).map_err(|e| e.to_string())?;
    let root = CryptoHasher::digest(&bytes).into();
    updates.insert(STATE.to_vec(), bytes);
    Ok((root, Some(updates)))
}
impl Validator {
    fn propose(
        &self,
        request: &ProduceBlockRequest<Store>,
    ) -> crate::Result<(Vec<u8>, Option<AppStateUpdates>)> {
        let tree = request.block_tree();
        let height = match request.parent_block() {
            None => 0,
            Some(hash) => tree
                .block_height(&hash)
                .ok()
                .flatten()
                .ok_or("missing height")?
                .int()
                .checked_add(1)
                .ok_or("height overflow")?,
        };
        let parent = tree.app_state(STATE).ok_or("missing state")?;
        let mut commands = self
            .transport
            .commands(self.index, request.cur_view().int());
        // 未提交请求随 view 转移，当前分支已有回执时跳过，分叉回滚后可重新打包。
        commands.retain(|cmd| tree.app_state(&receipt_key(&cmd.request_id)).is_none());
        let (state_root, updates) = execute(&parent, height, &commands)?;
        Ok((
            serde_json::to_vec(&Payload {
                commands,
                state_root,
            })?,
            updates,
        ))
    }
    fn validate(request: &ValidateBlockRequest<Store>) -> crate::Result<Option<AppStateUpdates>> {
        let block = request.proposed_block();
        let [datum] = block.data.vec().as_slice() else {
            return Err("invalid data".into());
        };
        if CryptoHash::new(CryptoHasher::digest(datum.bytes()).into()) != block.data_hash {
            return Err("invalid hash".into());
        }
        let payload: Payload = decode(datum.bytes())?;
        let tree = request.block_tree();
        let mut ids = HashSet::new();
        for cmd in &payload.commands {
            if cmd.request_id.trim().is_empty()
                || !ids.insert(&cmd.request_id)
                || tree.app_state(&receipt_key(&cmd.request_id)).is_some()
            {
                return Err("invalid request id".into());
            }
        }
        let parent = tree.app_state(STATE).ok_or("missing state")?;
        let (root, updates) = execute(&parent, block.height.int(), &payload.commands)?;
        if root != payload.state_root {
            return Err("invalid state root".into());
        }
        Ok(updates)
    }
}
impl App<Store> for Validator {
    fn produce_block(&mut self, request: ProduceBlockRequest<Store>) -> ProduceBlockResponse {
        let (bytes, app_state_updates) = self.propose(&request).unwrap_or_else(|error| {
            use std::io::Write;
            let _ = writeln!(std::io::stderr(), "出块失败 {error}");
            (Vec::default(), None)
        });
        ProduceBlockResponse {
            data_hash: CryptoHash::new(CryptoHasher::digest(&bytes).into()),
            data: Data::new(vec![Datum::new(bytes)]),
            app_state_updates,
            validator_set_updates: None,
        }
    }
    fn validate_block(&mut self, request: ValidateBlockRequest<Store>) -> ValidateBlockResponse {
        match Self::validate(&request) {
            Ok(app_state_updates) => ValidateBlockResponse::Valid {
                app_state_updates,
                validator_set_updates: None,
            },
            Err(_) => ValidateBlockResponse::Invalid,
        }
    }
    fn validate_block_for_sync(
        &mut self,
        request: ValidateBlockRequest<Store>,
    ) -> ValidateBlockResponse {
        self.validate_block(request)
    }
}

fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> serde_json::Result<T> {
    let mut reader = serde_json::Deserializer::from_slice(bytes);
    let value = T::deserialize(&mut reader)?;
    reader.end()?;
    Ok(value)
}

fn decode_receipt(id: &str, bytes: Option<&[u8]>) -> Result<CommittedReceipt, crate::SubmitError> {
    use std::io::Write;
    let read = || -> crate::Result<CommittedReceipt> {
        let receipt: CommittedReceipt = decode(bytes.ok_or("missing committed receipt")?)?;
        if receipt.request_id != id {
            return Err("receipt request_id mismatch".into());
        }
        Ok(receipt)
    };
    read().map_err(|error| {
        let _ = writeln!(std::io::stderr(), "已提交回执 {id:?} 解码失败 {error}");
        crate::SubmitError::InvalidReceipt
    })
}

#[cfg(test)]
pub(crate) mod tests;
