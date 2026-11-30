use common_entity::{ExecutionErrorV3, StateSinkV3, StateSourceV3, UseCaseExecutorV3};
use example_core_use_case::{
    TriggerScheduledCancelChanges, TriggerScheduledCancelCmd, TriggerScheduledCancelError,
    TriggerScheduledCancelUseCase,
};

pub fn execute_trigger_scheduled_cancel<OB>(
    command: &common_entity::LogEntry<TriggerScheduledCancelCmd>,
    outbound: &mut OB,
) -> Result<
    TriggerScheduledCancelChanges,
    ExecutionErrorV3<
        TriggerScheduledCancelError,
        <OB as StateSourceV3<TriggerScheduledCancelUseCase>>::Error,
        <OB as StateSinkV3<TriggerScheduledCancelUseCase>>::Error,
    >,
>
where
    OB: StateSourceV3<TriggerScheduledCancelUseCase> + StateSinkV3<TriggerScheduledCancelUseCase>,
{
    UseCaseExecutorV3.execute::<TriggerScheduledCancelUseCase, OB>(
        &TriggerScheduledCancelUseCase,
        command,
        outbound,
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use common_entity::{LogEntrySequencer, ReplayableDomainEvent};
    use example_core_use_case::{PartyId, ScheduledCancel, TriggerScheduledCancelState};

    use super::*;

    fn user() -> PartyId {
        PartyId::from("7")
    }
    const NOW_MS: u64 = 1_700_000_010_000;

    #[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
    #[error("fake trigger outbound error")]
    struct FakeError;

    #[derive(Debug)]
    struct FakeOutbound {
        state: TriggerScheduledCancelState,
        batches: Mutex<Vec<Vec<ReplayableDomainEvent>>>,
    }

    impl StateSourceV3<TriggerScheduledCancelUseCase> for FakeOutbound {
        type Error = FakeError;

        fn load_given_state(
            &self,
            _cmd: &common_entity::LogEntry<TriggerScheduledCancelCmd>,
        ) -> Result<TriggerScheduledCancelState, Self::Error> {
            Ok(self.state.clone())
        }
    }

    impl StateSinkV3<TriggerScheduledCancelUseCase> for FakeOutbound {
        type Error = FakeError;

        fn replay(&mut self, changed: &TriggerScheduledCancelChanges) -> Result<(), Self::Error> {
            use common_entity::ReplayableEntityChanges;
            self.record(
                &changed
                    .replayable_events()
                    .into_iter()
                    .cloned()
                    .collect::<Vec<_>>(),
            )
        }
    }

    impl FakeOutbound {
        fn due() -> Self {
            let mut schedule = ScheduledCancel::new(user());
            schedule
                .replace(Some(NOW_MS), NOW_MS - 5_000)
                .expect("fixture should arm");
            Self {
                state: TriggerScheduledCancelState {
                    scheduled_cancel: schedule,
                    spot_orders: Vec::new(),
                    spot_balances: Vec::new(),
                    perp_orders: Vec::new(),
                },
                batches: Mutex::new(Vec::new()),
            }
        }

        fn record(&self, events: &[ReplayableDomainEvent]) -> Result<(), FakeError> {
            self.batches
                .lock()
                .map_err(|_| FakeError)?
                .push(events.to_vec());
            Ok(())
        }
    }

    #[test]
    fn due_schedule_runs_shared_executor_and_all_sink_phases() {
        let command = LogEntrySequencer::from_metadata(
            9,
            NOW_MS,
            1,
            2,
            common_entity::SYSTEM_USER_ID.to_owned(),
            TriggerScheduledCancelCmd {
                party_id: user(),
                now_ms: NOW_MS,
            },
        );
        let mut outbound = FakeOutbound::due();

        let result = execute_trigger_scheduled_cancel(&command, &mut outbound)
            .expect("到期计划应通过共享执行器触发");

        assert_eq!(result.changed_schedule.after.cancel_at_ms(), None);
        let batches = outbound
            .batches
            .lock()
            .expect("test mutex should remain healthy");
        assert_eq!(batches.len(), 1);
    }
}
