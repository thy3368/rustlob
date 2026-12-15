use entity::{LogAttr, ReplayableDomainEvent, ReplayableEntityChanged, Shard, UseCaseV3};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReserveBalanceCommand {
    pub account_id: u64,
    pub amount: u64,
    pub lsn: u64,
    pub logical_ts: u64,
}

impl Shard for ReserveBalanceCommand {
    fn partition(&self) -> u8 {
        self.account_id as u8
    }
}

impl LogAttr for ReserveBalanceCommand {
    fn lsn(&self) -> u64 {
        self.lsn
    }

    fn logical_ts(&self) -> u64 {
        self.logical_ts
    }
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
    fn replayable_events(&self) -> Vec<&ReplayableDomainEvent> {
        Vec::with_capacity(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReserveBalanceError {
    InsufficientAvailableBalance,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ReserveBalanceUseCase;

impl UseCaseV3 for ReserveBalanceUseCase {
    type Command = ReserveBalanceCommand;
    type StateGiven = ReserveBalanceStateGiven;
    type Error = ReserveBalanceError;
    type StateChanged = ReserveBalanceStateChanged;

    fn compute_state_changed_only(
        &self,
        cmd: &Self::Command,
        state_given: &Self::StateGiven,
    ) -> Result<Self::StateChanged, Self::Error> {
        let available = state_given
            .available
            .checked_sub(cmd.amount)
            .ok_or(ReserveBalanceError::InsufficientAvailableBalance)?;

        Ok(ReserveBalanceStateChanged { available })
    }
}
