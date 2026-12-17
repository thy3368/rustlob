use crate::{LogEntry, UseCaseV3};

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
    fn replay(&mut self, state_changed: &F::StateChanged<'_>) -> Result<(), Self::Error>;
}

/// 从独立 source 装载权威状态，再由 sink 顺序执行可变副作用。
#[allow(clippy::type_complexity)]
pub fn execute_use_case_v3<'a, F, S, K>(
    arena: &'a crate::Bump,
    use_case: &F,
    command: &LogEntry<F::Command>,
    source: &S,
    changed: &mut F::StateChanged<'a>,
    sink: &mut K,
) -> Result<(), ExecutionErrorV3<F::Error, S::Error, K::Error>>
where
    F: UseCaseV3,
    S: StateSourceV3<F>,
    K: StateSinkV3<F>,
{
    execute_use_case_v3_with_buffer(arena, use_case, command, source, |_| changed, sink).map(|_| ())
}

/// 校验和加载各一次，允许按已验证的快照准备输出槽。
#[allow(clippy::type_complexity)]
pub fn execute_use_case_v3_with_buffer<'a, F, S, K, B>(
    arena: &'a crate::Bump,
    use_case: &F,
    command: &LogEntry<F::Command>,
    source: &S,
    prepare: impl FnOnce(&F::StateGiven) -> B,
    sink: &mut K,
) -> Result<B, ExecutionErrorV3<F::Error, S::Error, K::Error>>
where
    B: std::borrow::BorrowMut<F::StateChanged<'a>>,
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
    let mut buffer = prepare(&state_given);
    let changed = buffer.borrow_mut();
    use_case
        .compute_state_changed_only_into(arena, command, &state_given, changed)
        .map_err(ExecutionErrorV3::Business)?;
    sink.replay(changed).map_err(ExecutionErrorV3::Replay)?;
    Ok(buffer)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU8, Ordering};

    use super::*;
    use crate::{
        Bump, LogEntrySequencer, ReplayableDomainEventV7, ReplayableEntityChanged, UseCaseV3Kernel,
    };

    #[derive(Debug, Clone)]
    struct Probe {
        step: Arc<AtomicU8>,
        fail_at: u8,
        replayed: Option<u64>,
    }

    impl Probe {
        fn visit(&self, step: u8) -> Result<(), std::fmt::Error> {
            assert_eq!(
                self.step.swap(step, Ordering::Relaxed).checked_add(1),
                Some(step)
            );
            if self.fail_at == step {
                Err(std::fmt::Error)
            } else {
                Ok(())
            }
        }
    }

    #[derive(Debug, PartialEq, Eq)]
    struct Changed<'a>(&'a u64);

    impl ReplayableEntityChanged for Changed<'_> {
        fn replayable_events(&self) -> Vec<&ReplayableDomainEventV7<&Bump>> {
            Vec::default()
        }
    }

    impl UseCaseV3Kernel for Probe {
        type Command = u64;
        type StateGiven = u64;
        type StateChanged<'a> = Changed<'a>;
        type Error = std::fmt::Error;

        fn check_command_unchecked(&self, _: &LogEntry<u64>) -> Result<(), Self::Error> {
            self.visit(1)
        }

        fn validate_state_given_unchecked(
            &self,
            _: &LogEntry<u64>,
            _: &u64,
        ) -> Result<(), Self::Error> {
            self.visit(3)
        }

        fn compute_state_changed_into_unchecked<'a>(
            &self,
            arena: &'a Bump,
            cmd: &LogEntry<u64>,
            given: &u64,
            changed: &mut Changed<'a>,
        ) -> Result<(), Self::Error> {
            self.visit(4)?;
            *changed = Changed(arena.alloc(given.saturating_add(*cmd.payload())));
            Ok(())
        }
    }

    impl StateSourceV3<Probe> for Probe {
        type Error = std::fmt::Error;
        fn load_given_state(&self, _: &LogEntry<u64>) -> Result<u64, Self::Error> {
            self.visit(2)?;
            Ok(40)
        }
    }

    impl StateSinkV3<Probe> for Probe {
        type Error = std::fmt::Error;
        fn replay(&mut self, changed: &Changed<'_>) -> Result<(), Self::Error> {
            self.visit(5)?;
            self.replayed = Some(*changed.0);
            Ok(())
        }
    }

    #[test]
    fn stops_at_first_error_or_returns_the_replayed_change() {
        use ExecutionErrorV3::{Business, LoadState, Replay};
        let cmd = LogEntrySequencer::from_metadata_with_topic(
            0,
            0,
            1,
            0,
            0,
            crate::PartyId::default(),
            2,
        );
        let arena = Bump::with_capacity(1024);
        for (fail_at, expected) in [
            (1, Err(Business(std::fmt::Error))),
            (2, Err(LoadState(std::fmt::Error))),
            (3, Err(Business(std::fmt::Error))),
            (4, Err(Business(std::fmt::Error))),
            (5, Err(Replay(std::fmt::Error))),
            (6, Ok(())),
        ] {
            let probe = Probe {
                step: Arc::default(),
                fail_at,
                replayed: None,
            };
            let mut sink = probe.clone();
            let mut changed = Changed(&0);
            let result = execute_use_case_v3(&arena, &probe, &cmd, &probe, &mut changed, &mut sink);
            assert_eq!(probe.step.load(Ordering::Relaxed), fail_at.min(5));
            assert_eq!(result, expected);
            if result.is_ok() {
                assert_eq!(*changed.0, 42);
            }
            assert_eq!(sink.replayed, result.ok().map(|()| *changed.0));
        }
    }
}
