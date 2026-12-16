use common_entity::fsm_v2::Fsm as FsmV2;
use common_entity::{LogEntry, LogEntrySequencer, ReplayableDomainEvent};
use example_core_entity::{BalanceV2, BalanceV2Command, BalanceV2Error};

pub(crate) fn transition_balance(
    balance: &BalanceV2,
    lsn: u64,
    logical_ts: u64,
    command: BalanceV2Command,
) -> Result<BalanceV2, BalanceV2Error> {
    let command = LogEntrySequencer::from_metadata_with_topic(
        0,
        balance.partition(),
        lsn,
        logical_ts,
        0,
        balance.party_id().to_string(),
        command,
    );
    transition_fsm(balance, command)
}

pub(crate) fn transition_fsm<'cmd, T: FsmV2<'cmd>>(
    before: &T,
    command: LogEntry<T::Command>,
) -> Result<T, T::Error> {
    let mut after = before.clone();
    let mut event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
    event.field_changes.reserve(T::MAX_FIELD_CHANGES);
    transition_fsm_with_event(before, command, &mut after, &mut event)?;
    Ok(after)
}

pub(crate) fn transition_fsm_with_event<'cmd, T: FsmV2<'cmd>>(
    before: &T,
    command: LogEntry<T::Command>,
    after: &mut T,
    event: &mut ReplayableDomainEvent,
) -> Result<(), T::Error> {
    before.transition_into(command, after, event)
}
