use common_entity::fsm_v3::Fsm as FsmV3;
use common_entity::{LogEntry, LogEntrySequencer, ReplayableDomainEventV7};
use example_core_entity::{BalanceV2, BalanceV2Command, BalanceV2Error};

pub(crate) fn transition_balance<'a, P>(
    arena: &'a common_entity::Bump,
    parent: &LogEntry<P>,
    balance: &BalanceV2,
    command: BalanceV2Command,
) -> Result<(BalanceV2, ReplayableDomainEventV7<&'a common_entity::Bump>), BalanceV2Error> {
    transition_fsm(arena, balance, LogEntrySequencer::derive(parent, command))
}

pub(crate) fn transition_fsm<'a, T: FsmV3>(
    arena: &'a common_entity::Bump,
    before: &T,
    command: LogEntry<T::Command>,
) -> Result<(T, ReplayableDomainEventV7<&'a common_entity::Bump>), T::Error> {
    let mut after = *before;
    let mut event = common_entity::ReplayableDomainEventV7::slot(
        arena,
        u16::try_from(T::MAX_FIELD_CHANGES)
            .map_err(|_| T::Error::from(common_entity::EntityError::CapacityOverflow))?,
    );
    transition_fsm_with_event(before, command, &mut after, &mut event)?;
    Ok((after, event))
}

pub(crate) fn transition_fsm_with_event<T: FsmV3>(
    before: &T,
    command: LogEntry<T::Command>,
    after: &mut T,
    event: &mut ReplayableDomainEventV7<&common_entity::Bump>,
) -> Result<(), T::Error> {
    before.transition_into(command, after, event)
}
