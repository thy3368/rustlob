use common_entity::{execute_use_case_v3, ExecutionErrorV3, StateSinkV3, StateSourceV3};
use example_core_use_case::{
    TriggerScheduledCancelChanges, TriggerScheduledCancelCmd, TriggerScheduledCancelError,
    TriggerScheduledCancelUseCase,
};

pub fn execute_trigger_scheduled_cancel<S, K>(
    command: &common_entity::LogEntry<TriggerScheduledCancelCmd>,
    source: &S,
    sink: &mut K,
) -> Result<
    TriggerScheduledCancelChanges,
    ExecutionErrorV3<TriggerScheduledCancelError, S::Error, K::Error>,
>
where
    S: StateSourceV3<TriggerScheduledCancelUseCase>,
    K: StateSinkV3<TriggerScheduledCancelUseCase>,
{
    execute_use_case_v3(&TriggerScheduledCancelUseCase, command, source, sink)
}
