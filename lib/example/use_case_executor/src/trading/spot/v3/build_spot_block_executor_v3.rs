use common_entity::{
    EntityEventV7, ExecutionErrorV3, LogEntry, LogEntrySequencer, ReplayableDomainEventV7,
    ReplayableEntityChanged, StateSourceV3, UpdatedEntityEvents,
};
use example_core_entity::{BalanceV2, PlaceSpotOrderPipelineV2Cmd, SpotOrderV7};
use example_core_use_case::PlaceSpotOrderPipelineV2UseCase;
use example_core_use_case::pipe::line::place_spot_order_pipeline_v2::{
    PlaceSpotOrderPipelineV2Changes, PlaceSpotOrderPipelineV2Error, place_spot_order_pipeline_v2,
};
use example_core_use_case::pipe_line::cancel_spot_order::{
    CancelSpotOrderFsmV3Changes, CancelSpotOrderFsmV3Cmd, CancelSpotOrderFsmV3Error,
    CancelSpotOrderFsmV3UseCase,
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
                let result = (|| {
                    let given = <State4BuildBlock as StateSourceV3<
                        PlaceSpotOrderPipelineV2UseCase,
                    >>::load_given_state(state, &command)
                    .map_err(ExecutionErrorV3::LoadState)?;
                    let mut state_changed = place_spot_order_pipeline_v2(
                        arena,
                        command.clone(),
                        &given.maker_orders,
                        &given.base_balances,
                        &given.quote_balances,
                        given.trade_id_start,
                        given.maker_fee_bps,
                        given.taker_fee_bps,
                    )
                    .map_err(ExecutionErrorV3::Business)?;
                    execute_place_spot_order_v3(
                        arena,
                        &command,
                        state,
                        &mut state_changed,
                        &mut candidate,
                    )?;
                    Ok(state_changed)
                })();
                if result.is_ok() {
                    *state = candidate;
                }
                command_results.push(SpotBlockCommandExecutionV3::Place { command, result });
            }
            SpotBlockCommandV2::Cancel(payload) => {
                let command = LogEntrySequencer::derive(item, payload);
                let mut candidate = state.clone();
                let result = (|| {
                    let given = <State4BuildBlock as StateSourceV3<
                        CancelSpotOrderFsmV3UseCase,
                    >>::load_given_state(state, &command)
                    .map_err(ExecutionErrorV3::LoadState)?;
                    let order_event = common_entity::ReplayableDomainEventV7::slot(
                        arena,
                        SpotOrderV7::FIELD_COUNT,
                    );
                    let balance_event =
                        common_entity::ReplayableDomainEventV7::slot(arena, BalanceV2::FIELD_COUNT);
                    let mut state_changed = CancelSpotOrderFsmV3Changes {
                        order: UpdatedEntityEvents::from_event_slots(
                            given.order.clone(),
                            [order_event],
                        ),
                        balance: Some(UpdatedEntityEvents::from_event_slots(
                            given.balance.clone(),
                            [balance_event],
                        )),
                    };
                    execute_cancel_spot_order_v3_in_build_block(
                        arena,
                        &command,
                        state,
                        &mut state_changed,
                        &mut candidate,
                    )?;
                    Ok(state_changed)
                })();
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
