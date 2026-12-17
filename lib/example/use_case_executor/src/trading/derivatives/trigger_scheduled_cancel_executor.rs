use common_entity::{ExecutionErrorV4, StateSinkV4, StateSourceV4, execute_use_case_v4};
use example_core_use_case::{
    TriggerScheduledCancelChanges, TriggerScheduledCancelCmd, TriggerScheduledCancelError,
    TriggerScheduledCancelUseCase,
};

pub fn execute_trigger_scheduled_cancel<'a, S, K>(
    arena: &'a common_entity::Bump,
    command: &common_entity::LogEntry<TriggerScheduledCancelCmd>,
    source: &S,
    sink: &mut K,
) -> Result<
    TriggerScheduledCancelChanges<'a>,
    ExecutionErrorV4<TriggerScheduledCancelError, S::Error, K::Error>,
>
where
    S: StateSourceV4<TriggerScheduledCancelUseCase>,
    K: StateSinkV4<TriggerScheduledCancelUseCase>,
{
    execute_use_case_v4(arena, &TriggerScheduledCancelUseCase, command, source, sink)
}
