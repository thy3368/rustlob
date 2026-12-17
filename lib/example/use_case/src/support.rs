use common_entity::fsm_v4::FsmV4;
use common_entity::{LogEntry, LogEntrySequencer, ReplayableDomainEventV7};
use example_core_entity::{BalanceV2, BalanceV2Command, BalanceV2Error};

pub(crate) fn transition_balance<'a, P>(
    arena: &'a common_entity::Bump,
    parent: &LogEntry<P>,
    balance: &BalanceV2,
    command: BalanceV2Command,
) -> Result<(BalanceV2, ReplayableDomainEventV7<&'a common_entity::Bump>), BalanceV2Error> {
    balance.transition(LogEntrySequencer::derive(parent, command), arena)
}
