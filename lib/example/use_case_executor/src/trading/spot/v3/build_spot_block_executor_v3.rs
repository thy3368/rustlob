use common_entity::{ExecutionErrorV3, LogEntry, LogEntrySequencer, ReplayableEntityChanged};
use example_core_entity::PlaceSpotOrderPipelineV2Cmd;
use example_core_use_case::pipe::line::place_spot_order_pipeline_v2::{
    PlaceSpotOrderPipelineV2Changes, PlaceSpotOrderPipelineV2Error,
};
use example_core_use_case::pipe_line::cancel_spot_order::{
    CancelSpotOrderFsmV3Changes, CancelSpotOrderFsmV3Cmd, CancelSpotOrderFsmV3Error,
};
use example_outbound_adapter::database::build_block_cancel_spot_order::CancelSpotOrderBuildBlockSinkError;
use example_outbound_adapter::database::{
    CancelSpotOrderBuildBlockSourceError, PlaceSpotOrderBuildBlockSinkError,
    PlaceSpotOrderBuildBlockSourceError, State4BuildBlock,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::cancel_spot_order_executor_v3::execute_cancel_spot_order_v3_in_build_block;
use super::place_spot_order_executor_v3::execute_place_spot_order_v3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpotBlockCmds {
    pub items: Vec<LogEntry<SpotBlockCommandV2>>,
}

impl SpotBlockCmds {
    pub fn validate(&self) -> Result<(), SpotBlockErrorV2> {
        Self::validate_entries(&self.items)
    }

    pub fn validate_entries(
        items: &[LogEntry<SpotBlockCommandV2>],
    ) -> Result<(), SpotBlockErrorV2> {
        let first = items.first().ok_or(SpotBlockErrorV2::EmptyCommands)?;
        for pair in items.windows(2) {
            if pair[0].lsn() >= pair[1].lsn() {
                return Err(SpotBlockErrorV2::NonIncreasingLsn);
            }
            if pair[0].logical_ts() >= pair[1].logical_ts() {
                return Err(SpotBlockErrorV2::NonIncreasingLogicalTimestamp);
            }
        }
        if items
            .iter()
            .any(|item| item.topic() != first.topic() || item.partition() != first.partition())
        {
            return Err(SpotBlockErrorV2::MixedShard);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpotBlockCommandV2 {
    Place(PlaceSpotOrderPipelineV2Cmd),
    Cancel(CancelSpotOrderFsmV3Cmd),
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SpotBlockErrorV2 {
    #[error("spot block must contain at least one command")]
    EmptyCommands,
    #[error("command LSNs must be strictly increasing")]
    NonIncreasingLsn,
    #[error("command logical timestamps must be strictly increasing")]
    NonIncreasingLogicalTimestamp,
    #[error("all commands must use the same topic and partition")]
    MixedShard,
}

pub type PlaceSpotBlockExecutionResult<'a> = Result<
    PlaceSpotOrderPipelineV2Changes<'a>,
    ExecutionErrorV3<
        PlaceSpotOrderPipelineV2Error,
        PlaceSpotOrderBuildBlockSourceError,
        PlaceSpotOrderBuildBlockSinkError,
    >,
>;

pub type CancelSpotBlockExecutionResult<'a> = Result<
    CancelSpotOrderFsmV3Changes<'a>,
    ExecutionErrorV3<
        CancelSpotOrderFsmV3Error,
        CancelSpotOrderBuildBlockSourceError,
        CancelSpotOrderBuildBlockSinkError,
    >,
>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpotBlockCommandExecutionV3<'a> {
    Place {
        command: LogEntry<PlaceSpotOrderPipelineV2Cmd>,
        result: PlaceSpotBlockExecutionResult<'a>,
    },
    Cancel {
        command: LogEntry<CancelSpotOrderFsmV3Cmd>,
        result: CancelSpotBlockExecutionResult<'a>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpotBlockExecutionV3<'a> {
    pub command_results: Vec<SpotBlockCommandExecutionV3<'a>>,
}

impl ReplayableEntityChanged for SpotBlockExecutionV3<'_> {
    fn replayable_events(
        &self,
    ) -> Vec<&common_entity::ReplayableDomainEventV7<&common_entity::Bump>> {
        self.command_results
            .iter()
            .flat_map(|item| match item {
                SpotBlockCommandExecutionV3::Place {
                    result: Ok(result), ..
                } => result.replayable_events(),
                SpotBlockCommandExecutionV3::Cancel {
                    result: Ok(result), ..
                } => result.replayable_events(),
                _ => Vec::new(),
            })
            .collect()
    }
}

pub fn build_block_spot_v3<'a>(
    arena: &'a common_entity::Bump,
    cmds: &[LogEntry<SpotBlockCommandV2>],
    state: &mut State4BuildBlock,
) -> Result<SpotBlockExecutionV3<'a>, SpotBlockErrorV2> {
    SpotBlockCmds::validate_entries(cmds)?;
    let mut command_results = Vec::with_capacity(cmds.len());
    for item in cmds {
        match item.payload().clone() {
            SpotBlockCommandV2::Place(payload) => {
                let command = LogEntrySequencer::derive(item, payload);
                let mut candidate = state.clone();
                let mut changed = PlaceSpotOrderPipelineV2Changes::Empty;
                let result = execute_place_spot_order_v3(
                    arena,
                    &command,
                    state,
                    &mut changed,
                    &mut candidate,
                )
                .map(|()| changed);
                if result.is_ok() {
                    *state = candidate;
                }
                command_results.push(SpotBlockCommandExecutionV3::Place { command, result });
            }
            SpotBlockCommandV2::Cancel(payload) => {
                let command = LogEntrySequencer::derive(item, payload);
                let mut candidate = state.clone();
                let result = execute_cancel_spot_order_v3_in_build_block(
                    arena,
                    &command,
                    state,
                    &mut candidate,
                );
                if result.is_ok() {
                    *state = candidate;
                }
                command_results.push(SpotBlockCommandExecutionV3::Cancel { command, result });
            }
        }
    }
    Ok(SpotBlockExecutionV3 { command_results })
}

// RocksDB 持久化由调用方在执行完成后通过 outbound adapter 显式完成第二阶段。

#[cfg(test)]
mod tests {
    use example_core_entity::common::identifiers::OrderId;

    use super::*;

    #[test]
    fn failed_cancels_preserve_state_and_record_errors_in_order() {
        let mut state = State4BuildBlock {
            next_trade_id: 7,
            maker_fee_bps: 1,
            taker_fee_bps: 2,
            spot_symbol_lob: Default::default(),
            user_symbol_quote_balance: Default::default(),
            user_symbol_base_balance: Default::default(),
            user_symbol_trades: Default::default(),
            user_symbol_orders: Default::default(),
        };
        let before = state.clone();
        let commands = [0, 1].map(|id| {
            LogEntrySequencer::from_metadata_with_topic(
                0,
                0,
                id,
                id,
                0,
                common_entity::PartyId::default(),
                SpotBlockCommandV2::Cancel(CancelSpotOrderFsmV3Cmd {
                    order_id: OrderId::Oid(id),
                }),
            )
        });
        let arena = common_entity::Bump::new();
        let result = build_block_spot_v3(&arena, &commands, &mut state);
        assert_eq!(state, before);
        assert!(matches!(
            result
                .as_ref()
                .map(|block| block.command_results.as_slice()),
            Ok([
                SpotBlockCommandExecutionV3::Cancel {
                    result: Err(ExecutionErrorV3::Business(
                        CancelSpotOrderFsmV3Error::InvalidOid
                    )),
                    ..
                },
                SpotBlockCommandExecutionV3::Cancel {
                    result: Err(ExecutionErrorV3::LoadState(_)),
                    ..
                }
            ])
        ));
    }
}
