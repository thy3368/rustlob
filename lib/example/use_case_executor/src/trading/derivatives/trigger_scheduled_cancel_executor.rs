use common_entity::{ExecutionErrorV3, StateSinkV3, StateSourceV3, execute_use_case_v3};
use example_core_use_case::{
    TriggerScheduledCancelChanges, TriggerScheduledCancelCmd, TriggerScheduledCancelError,
    TriggerScheduledCancelUseCase,
};

pub fn execute_trigger_scheduled_cancel<'a, S, K>(
    arena: &'a common_entity::Bump,
    command: &common_entity::LogEntry<TriggerScheduledCancelCmd>,
    source: &S,
    state_changed: &mut TriggerScheduledCancelChanges<'a>,
    sink: &mut K,
) -> Result<(), ExecutionErrorV3<TriggerScheduledCancelError, S::Error, K::Error>>
where
    S: StateSourceV3<TriggerScheduledCancelUseCase>,
    K: StateSinkV3<TriggerScheduledCancelUseCase>,
{
    execute_use_case_v3(
        arena,
        &TriggerScheduledCancelUseCase,
        command,
        source,
        state_changed,
        sink,
    )
}
