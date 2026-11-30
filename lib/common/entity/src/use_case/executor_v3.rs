use std::collections::HashSet;

use crate::{
    LogAttr, ReplayableDomainEvent, ReplayableEntityChanges, UseCaseContractError, UseCaseV3,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct UseCaseExecutorV3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecutionErrorV3<BE, LE, OE> {
    Business(BE),
    Contract(UseCaseContractError),
    LoadState(LE),
    Persist(OE),
    Replay(OE),
    Publish(OE),
}

pub trait StateSourceV3<F>: Send + Sync
where
    F: UseCaseV3,
{
    type Error: std::error::Error;
    fn load_given_state(&self, command: &F::Command) -> Result<F::StateGiven, Self::Error>;
}

/// Outbound 持久化和发布业务事件，并用权威 `StateChanged` 更新本地投影。
pub trait StateSinkV3<F: UseCaseV3>: Send + Sync {
    type Error: std::error::Error;
    //todo 去掉 persist publish
    fn persist(&mut self, events: &[&ReplayableDomainEvent]) -> Result<(), Self::Error>;
    fn replay(&mut self, state_changed: &F::StateChanged) -> Result<(), Self::Error>;
    fn publish(&mut self, events: &[&ReplayableDomainEvent]) -> Result<(), Self::Error>;
}

impl UseCaseExecutorV3 {
    /// 同一 outbound 同时承担 source/sink 时，先完成只读装载，再顺序执行可变副作用。
    pub fn execute<F, OB>(
        &self,
        use_case: &F,
        command: &F::Command,
        outbound: &mut OB,
    ) -> Result<
        F::StateChanged,
        ExecutionErrorV3<F::Error, <OB as StateSourceV3<F>>::Error, <OB as StateSinkV3<F>>::Error>,
    >
    where
        F: UseCaseV3,
        OB: StateSourceV3<F> + StateSinkV3<F>,
    {
        use_case
            .check_command(command)
            .map_err(ExecutionErrorV3::Business)?;
        let state_given = outbound
            .load_given_state(command)
            .map_err(ExecutionErrorV3::LoadState)?;
        use_case
            .validate_state_given(command, &state_given)
            .map_err(ExecutionErrorV3::Business)?;
        let state_changed = use_case
            .compute_state_changed_only(command, &state_given)
            .map_err(ExecutionErrorV3::Business)?;
        let events = state_changed.replayable_events();
        validate_events(command, &events).map_err(ExecutionErrorV3::Contract)?;
        outbound
            .persist(&events)
            .map_err(ExecutionErrorV3::Persist)?;
        outbound
            .replay(&state_changed)
            .map_err(ExecutionErrorV3::Replay)?;
        outbound
            .publish(&events)
            .map_err(ExecutionErrorV3::Publish)?;
        Ok(state_changed)
    }
}

fn validate_events(
    command: &impl LogAttr,
    events: &[&ReplayableDomainEvent],
) -> Result<(), UseCaseContractError> {
    if events.is_empty() {
        return Err(UseCaseContractError::EmptyEvents);
    }
    let mut keys = HashSet::with_capacity(events.len());
    let mut previous = None;
    for (event_index, event) in events.iter().enumerate() {
        if event.lsn != command.lsn() || event.logical_ts != command.logical_ts() {
            return Err(UseCaseContractError::EventMetadataMismatch {
                event_index,
                expected_lsn: command.lsn(),
                actual_lsn: event.lsn,
                expected_logical_ts: command.logical_ts(),
                actual_logical_ts: event.logical_ts,
            });
        }
        if !keys.insert((
            event.lsn,
            event.command_index,
            event.entity_type,
            event.entity_id,
        )) {
            return Err(UseCaseContractError::DuplicateEventKey {
                lsn: event.lsn,
                command_index: event.command_index,
                entity_type: event.entity_type,
                entity_id: event.entity_id,
            });
        }
        let position = (event.lsn, event.command_index);
        if previous.is_some_and(|previous| position <= previous) {
            return Err(UseCaseContractError::EventPositionOutOfOrder { event_index });
        }
        previous = Some(position);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LogEntry, ReplayableDomainEvent};

    fn command() -> LogEntry<()> {
        LogEntry::new_with_topic(1, 2, 10, 20, 0, 0, String::new(), ())
    }

    fn event(command_index: u32, entity_id: u64) -> ReplayableDomainEvent {
        ReplayableDomainEvent::new_at(1, 2, 20, 0, 0, 10, command_index, entity_id, 3, 1)
    }

    #[test]
    fn rejects_empty_events() {
        assert_eq!(
            validate_events(&command(), &[]),
            Err(UseCaseContractError::EmptyEvents)
        );
    }

    #[test]
    fn rejects_event_metadata_mismatch() {
        let mut value = event(0, 1);
        value.logical_ts = 21;
        assert!(matches!(
            validate_events(&command(), &[&value]),
            Err(UseCaseContractError::EventMetadataMismatch { event_index: 0, .. })
        ));
    }

    #[test]
    fn rejects_out_of_order_positions() {
        let first = event(1, 1);
        let second = event(0, 2);
        assert_eq!(
            validate_events(&command(), &[&first, &second]),
            Err(UseCaseContractError::EventPositionOutOfOrder { event_index: 1 })
        );
    }

    #[test]
    fn duplicate_key_has_specific_contract_error() {
        let value = event(0, 1);
        assert_eq!(
            validate_events(&command(), &[&value, &value]),
            Err(UseCaseContractError::DuplicateEventKey {
                lsn: 10,
                command_index: 0,
                entity_type: 3,
                entity_id: 1,
            })
        );
    }
}
