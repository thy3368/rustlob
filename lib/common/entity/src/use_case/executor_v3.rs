use crate::{LogEntry, LogEntryMetadata, ReplayableEntityChanged, UseCaseV3};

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
    fn load_given_state(
        &self,
        command: &LogEntry<F::Command>,
    ) -> Result<F::StateGiven, Self::Error>;
}

/// Outbound 通过权威 `StateChanged` 完成唯一一次 replay/写入。
pub trait StateSinkV3<F: UseCaseV3>: Send + Sync {
    type Error: std::error::Error;
    fn replay(&mut self, state_changed: &F::StateChanged) -> Result<(), Self::Error>;
}

/// 从独立 source 装载权威状态，再由 sink 顺序执行可变副作用。
/// todo 他能变成0分配？
#[allow(clippy::type_complexity)]
pub fn execute_use_case_v3<F, S, K>(
    use_case: &F,
    command: &LogEntry<F::Command>,
    source: &S,
    state_changed: &mut F::StateChanged,
    sink: &mut K,
) -> Result<(), ExecutionErrorV3<F::Error, S::Error, K::Error>>
where
    F: UseCaseV3,
    S: StateSourceV3<F>,
    K: StateSinkV3<F>,
{
    use_case
        .check_command(command)
        .map_err(ExecutionErrorV3::Business)?;
    let state_given = source
        .load_given_state(command)
        .map_err(ExecutionErrorV3::LoadState)?;
    use_case
        .validate_state_given(command, &state_given)
        .map_err(ExecutionErrorV3::Business)?;
    use_case
        .compute_state_changed_only_into(command, &state_given, state_changed)
        .map_err(ExecutionErrorV3::Business)?;
    // validate_events(command.metadata(), state_changed).map_err(ExecutionErrorV3::Contract)?;
    sink.replay(state_changed)
        .map_err(ExecutionErrorV3::Replay)?;
    Ok(())
}

// fn validate_events(
//     metadata: &LogEntryMetadata,
//     state_changed: &impl ReplayableEntityChanged,
// ) -> Result<(), UseCaseContractError> {
//     let mut event_count = 0usize;
//     let mut previous_command_index = None;
//     let mut error = None;
//     state_changed.for_each_replayable_event(&mut |event| {
//         if error.is_some() {
//             return;
//         }
//         let event_index = event_count;
//         event_count = event_count.saturating_add(1);
//         if event.lsn != metadata.lsn() || event.logical_ts != metadata.logical_ts() {
//             error = Some(UseCaseContractError::EventMetadataMismatch {
//                 event_index,
//                 expected_lsn: metadata.lsn(),
//                 actual_lsn: event.lsn,
//                 expected_logical_ts: metadata.logical_ts(),
//                 actual_logical_ts: event.logical_ts,
//             });
//             return;
//         }
//         if previous_command_index.is_some_and(|previous| event.command_index <= previous) {
//             error = Some(UseCaseContractError::EventPositionOutOfOrder { event_index });
//             return;
//         }
//         previous_command_index = Some(event.command_index);
//     });
//     if let Some(error) = error {
//         return Err(error);
//     }
//     if event_count == 0 {
//         return Err(UseCaseContractError::EmptyEvents);
//     }
//     Ok(())
// }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LogEntrySequencer, ReplayableDomainEvent, ReplayableEntityChanged};

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Command {
        fail: bool,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Changed {
        events: Vec<ReplayableDomainEvent>,
    }

    impl ReplayableEntityChanged for Changed {
        fn replayable_events(&self) -> Vec<&ReplayableDomainEvent> {
            self.events.iter().collect()
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum BusinessError {
        Rejected,
        ComputeRejected,
    }

    #[derive(Debug, Clone, Copy)]
    struct TestUseCase;

    impl crate::UseCaseV3Kernel for TestUseCase {
        type Command = Command;
        type StateGiven = Vec<ReplayableDomainEvent>;
        type Error = BusinessError;
        type StateChanged = Changed;

        fn check_command_unchecked(
            &self,
            command: &LogEntry<Self::Command>,
        ) -> Result<(), Self::Error> {
            if command.fail {
                Err(BusinessError::Rejected)
            } else {
                Ok(())
            }
        }

        fn compute_state_changed_only_into_unchecked(
            &self,
            _command: &LogEntry<Self::Command>,
            state: &Self::StateGiven,
            state_changed: &mut Self::StateChanged,
        ) -> Result<(), Self::Error> {
            if state.first().is_some_and(|event| event.command_index == 99) {
                return Err(BusinessError::ComputeRejected);
            }
            state_changed.events.clone_from(state);
            Ok(())
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct TestError;

    impl std::fmt::Display for TestError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("test error")
        }
    }

    impl std::error::Error for TestError {}

    struct Source {
        events: Vec<ReplayableDomainEvent>,
    }

    impl StateSourceV3<TestUseCase> for Source {
        type Error = TestError;

        fn load_given_state(
            &self,
            _command: &LogEntry<Command>,
        ) -> Result<Vec<ReplayableDomainEvent>, Self::Error> {
            Ok(self.events.clone())
        }
    }

    #[derive(Default)]
    struct Sink {
        replayed: bool,
    }

    impl StateSinkV3<TestUseCase> for Sink {
        type Error = TestError;

        fn replay(&mut self, _state_changed: &Changed) -> Result<(), Self::Error> {
            self.replayed = true;
            Ok(())
        }
    }

    fn command(fail: bool) -> LogEntry<Command> {
        LogEntrySequencer::from_metadata_with_topic_at(
            1,
            2,
            10,
            3,
            20,
            30,
            "party".into(),
            Command { fail },
        )
    }

    fn event(lsn: u64, command_index: u32, logical_ts: u64) -> ReplayableDomainEvent {
        ReplayableDomainEvent::new_at(1, 2, logical_ts, 0, 0, lsn, command_index, 40, 5, 1)
    }

    #[test]
    fn executes_and_replays_valid_events() {
        let source = Source {
            events: vec![event(10, 3, 20)],
        };
        let mut sink = Sink::default();
        let mut changed = Changed { events: Vec::new() };

        execute_use_case_v3(
            &TestUseCase,
            &command(false),
            &source,
            &mut changed,
            &mut sink,
        )
        .expect("valid execution should succeed");

        assert_eq!(changed.events.len(), 1);
        assert!(sink.replayed);
    }

    #[test]
    fn business_failure_stops_before_load_and_replay() {
        let source = Source { events: vec![] };
        let mut sink = Sink::default();
        let mut changed = Changed { events: Vec::new() };

        let error = execute_use_case_v3(
            &TestUseCase,
            &command(true),
            &source,
            &mut changed,
            &mut sink,
        )
        .expect_err("invalid command should fail");

        assert_eq!(error, ExecutionErrorV3::Business(BusinessError::Rejected));
        assert!(!sink.replayed);
    }

    #[test]
    fn compute_failure_is_reported_as_business_error() {
        let source = Source {
            events: vec![event(10, 99, 20)],
        };
        let mut sink = Sink::default();
        let mut changed = Changed { events: Vec::new() };

        let error = execute_use_case_v3(
            &TestUseCase,
            &command(false),
            &source,
            &mut changed,
            &mut sink,
        )
        .expect_err("compute business error should fail execution");

        assert_eq!(
            error,
            ExecutionErrorV3::Business(BusinessError::ComputeRejected)
        );
        assert!(!sink.replayed);
    }

    #[test]
    fn rejects_empty_events() {
        let source = Source { events: vec![] };
        let mut sink = Sink::default();
        let mut changed = Changed { events: Vec::new() };

        let error = execute_use_case_v3(
            &TestUseCase,
            &command(false),
            &source,
            &mut changed,
            &mut sink,
        )
        .expect_err("empty events should violate the contract");

        assert_eq!(
            error,
            ExecutionErrorV3::Contract(UseCaseContractError::EmptyEvents)
        );
        assert!(!sink.replayed);
    }

    #[test]
    fn rejects_event_metadata_mismatch() {
        let source = Source {
            events: vec![event(11, 3, 20)],
        };
        let mut sink = Sink::default();
        let mut changed = Changed { events: Vec::new() };

        let error = execute_use_case_v3(
            &TestUseCase,
            &command(false),
            &source,
            &mut changed,
            &mut sink,
        )
        .expect_err("mismatched metadata should violate the contract");

        assert_eq!(
            error,
            ExecutionErrorV3::Contract(UseCaseContractError::EventMetadataMismatch {
                event_index: 0,
                expected_lsn: 10,
                actual_lsn: 11,
                expected_logical_ts: 20,
                actual_logical_ts: 20,
            })
        );
        assert!(!sink.replayed);
    }

    #[test]
    fn rejects_event_positions_out_of_order() {
        let source = Source {
            events: vec![event(10, 4, 20), event(10, 3, 20)],
        };
        let mut sink = Sink::default();
        let mut changed = Changed { events: Vec::new() };

        let error = execute_use_case_v3(
            &TestUseCase,
            &command(false),
            &source,
            &mut changed,
            &mut sink,
        )
        .expect_err("event positions must be strictly increasing");

        assert_eq!(
            error,
            ExecutionErrorV3::Contract(UseCaseContractError::EventPositionOutOfOrder {
                event_index: 1,
            })
        );
        assert!(!sink.replayed);
    }
}
