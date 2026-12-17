use common_entity::fsm_v4::FsmV4;
use common_entity::{LogEntry, ReplayableDomainEventV7, UpdatedEntityEvents};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::entity::{BalanceV2, BalanceV2Command, BalanceV2Error};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DepositQuoteCmd {
    pub party_id: String,
    pub amount: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepositQuoteState {
    pub quote_balance: BalanceV2,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DepositQuoteError {
    #[error("deposit amount must be greater than zero")]
    InvalidAmount,
    #[error("arithmetic overflow while deriving business result")]
    ArithmeticOverflow,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepositQuoteChanges<'a> {
    pub updated_quote_balance: UpdatedEntityEvents<'a, BalanceV2>,
}

impl<'a> common_entity::ReplayableEntityChanged for DepositQuoteChanges<'a> {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEventV7<&common_entity::Bump>> {
        self.updated_quote_balance.replayable_events()
    }
}

impl<'a> DepositQuoteChanges<'a> {
    pub fn preallocated(_arena: &'a common_entity::Bump, balance: BalanceV2) -> Self {
        Self {
            updated_quote_balance: UpdatedEntityEvents::empty(balance),
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct DepositQuoteUseCase;

impl common_entity::UseCaseV3Kernel for DepositQuoteUseCase {
    type Command = DepositQuoteCmd;
    type StateGiven = DepositQuoteState;
    type Error = DepositQuoteError;
    type StateChanged<'a> = DepositQuoteChanges<'a>;

    fn check_command_unchecked(&self, cmd: &LogEntry<Self::Command>) -> Result<(), Self::Error> {
        if cmd.amount == 0 {
            return Err(DepositQuoteError::InvalidAmount);
        }

        Ok(())
    }

    fn validate_state_given_unchecked(
        &self,
        _cmd: &LogEntry<Self::Command>,
        _state: &Self::StateGiven,
    ) -> Result<(), Self::Error> {
        Ok(())
    }

    fn compute_state_changed_into_unchecked<'a>(
        &self,
        arena: &'a common_entity::Bump,
        cmd: &LogEntry<Self::Command>,
        state: &Self::StateGiven,
        state_changed: &mut Self::StateChanged<'a>,
    ) -> Result<(), Self::Error> {
        let command = common_entity::LogEntrySequencer::derive(
            cmd,
            BalanceV2Command::CreditAvailable {
                amount: cmd.amount.into(),
            },
        );
        let (after, event) = state
            .quote_balance
            .transition(command, arena)
            .map_err(map_balance_error)?;
        state_changed.updated_quote_balance = UpdatedEntityEvents::new(after, [event]);
        Ok(())
    }
}

impl DepositQuoteUseCase {
    pub const fn role(&self) -> &'static str {
        "Treasury"
    }
}
fn map_balance_error(error: BalanceV2Error) -> DepositQuoteError {
    match error {
        BalanceV2Error::InvalidAmount => DepositQuoteError::InvalidAmount,
        BalanceV2Error::Replay(_)
        | BalanceV2Error::ArithmeticOverflow
        | BalanceV2Error::InsufficientAvailableBalance
        | BalanceV2Error::InsufficientFrozenBalance
        | BalanceV2Error::BalanceClosed
        | BalanceV2Error::CannotCloseNonZeroBalance
        | BalanceV2Error::StaleLsn { .. } => DepositQuoteError::ArithmeticOverflow,
    }
}
