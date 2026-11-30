use crate::{LogAttr, ReplayableDomainEvent, ReplayableEntityChanges, UseCaseV3};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UseCaseContractError {
    EmptyEvents,
    EventMetadataMismatch {
        event_index: usize,
        expected_lsn: u64,
        actual_lsn: u64,
        expected_logical_ts: u64,
        actual_logical_ts: u64,
    },
    EventPositionOutOfOrder {
        event_index: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecutionErrorV3<BE, LE, OE> {
    Business(BE),
    Contract(UseCaseContractError),
    LoadState(LE),
    Replay(OE),
}

pub trait StateSourceV3<F>: Send + Sync
where
    F: UseCaseV3,
{
    type Error: std::error::Error;
    fn load_given_state(&self, command: &F::Command) -> Result<F::StateGiven, Self::Error>;
}

/// Outbound 通过权威 `StateChanged` 完成唯一一次 replay/写入。
pub trait StateSinkV3<F: UseCaseV3>: Send + Sync {
    type Error: std::error::Error;
    fn replay(&mut self, state_changed: &F::StateChanged) -> Result<(), Self::Error>;
}

/// 同一 outbound 同时承担 source/sink 时，先完成只读装载，再顺序执行可变副作用。
#[allow(clippy::type_complexity)]
pub fn execute_use_case_v3<F, OB>(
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
        .replay(&state_changed)
        .map_err(ExecutionErrorV3::Replay)?;
    Ok(state_changed)
}

fn validate_events(
    command: &impl LogAttr,
    events: &[&ReplayableDomainEvent],
) -> Result<(), UseCaseContractError> {
    if events.is_empty() {
        return Err(UseCaseContractError::EmptyEvents);
    }
    let mut previous_command_index = None;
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
        if previous_command_index.is_some_and(|previous| event.command_index <= previous) {
            return Err(UseCaseContractError::EventPositionOutOfOrder { event_index });
        }
        previous_command_index = Some(event.command_index);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LogEntry, ReplayableDomainEvent};

    fn command() -> LogEntry<()> {
        LogEntry::new_with_topic(1, 2, 10, 20, 0, 0, "test-user".to_owned(), ())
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
    fn rejects_duplicate_positions_as_out_of_order() {
        let first = event(0, 1);
        let second = event(0, 2);
        assert_eq!(
            validate_events(&command(), &[&first, &second]),
            Err(UseCaseContractError::EventPositionOutOfOrder { event_index: 1 })
        );
    }
}
