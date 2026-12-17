use entity::{LogEntry, ReplayableDomainEventV7, ReplayableEntityChanged};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReserveBalanceCommand {
    pub account_id: u64,
    pub amount: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReserveBalanceStateGiven {
    pub available: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReserveBalanceStateChanged {
    pub available: u64,
}

impl ReplayableEntityChanged for ReserveBalanceStateChanged {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEventV7<&entity::Bump>> {
        Vec::with_capacity(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReserveBalanceError {
    InsufficientAvailableBalance,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ReserveBalanceUseCase;

impl entity::UseCaseV3Kernel for ReserveBalanceUseCase {
    type Command = ReserveBalanceCommand;
    type StateGiven = ReserveBalanceStateGiven;
    type Error = ReserveBalanceError;
    type StateChanged<'a> = ReserveBalanceStateChanged;

    fn compute_state_changed_only_into_unchecked<'a>(
        &self,
        _arena: &'a entity::Bump,
        cmd: &LogEntry<Self::Command>,
        state_given: &Self::StateGiven,
        state_changed: &mut Self::StateChanged<'a>,
    ) -> Result<(), Self::Error> {
        let available = state_given
            .available
            .checked_sub(cmd.amount)
            .ok_or(ReserveBalanceError::InsufficientAvailableBalance)?;

        *state_changed = ReserveBalanceStateChanged { available };
        Ok(())
    }
}
