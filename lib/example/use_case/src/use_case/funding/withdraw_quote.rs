use common_entity::{EntityEventV7, LogEntry, ReplayableDomainEventV7, UpdatedEntityEvents};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::entity::{BalanceV2, BalanceV2Command, BalanceV2Error};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WithdrawQuoteCmd {
    pub party_id: String,
    pub amount: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WithdrawQuoteState {
    pub quote_balance: BalanceV2,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum WithdrawQuoteError {
    #[error("withdraw amount must be greater than zero")]
    InvalidAmount,
    #[error("insufficient quote balance")]
    InsufficientQuoteBalance,
    #[error("arithmetic overflow while deriving business result")]
    ArithmeticOverflow,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WithdrawQuoteChanges<'a> {
    pub updated_quote_balance: UpdatedEntityEvents<'a, BalanceV2>,
}

impl<'a> common_entity::ReplayableEntityChanged for WithdrawQuoteChanges<'a> {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEventV7<&common_entity::Bump>> {
        self.updated_quote_balance.replayable_events()
    }
}

impl<'a> WithdrawQuoteChanges<'a> {
    pub fn preallocated(arena: &'a common_entity::Bump, balance: BalanceV2) -> Self {
        let event = common_entity::ReplayableDomainEventV7::slot(arena, BalanceV2::FIELD_COUNT);
        Self {
            updated_quote_balance: UpdatedEntityEvents::from_event_slots(balance, [event]),
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct WithdrawQuoteUseCase;

impl common_entity::UseCaseV3Kernel for WithdrawQuoteUseCase {
    type Command = WithdrawQuoteCmd;
    type StateGiven = WithdrawQuoteState;
    type Error = WithdrawQuoteError;
    type StateChanged<'a> = WithdrawQuoteChanges<'a>;

    fn check_command_unchecked(&self, cmd: &LogEntry<Self::Command>) -> Result<(), Self::Error> {
        if cmd.amount == 0 {
            return Err(WithdrawQuoteError::InvalidAmount);
        }

        Ok(())
    }

    fn validate_state_given_unchecked(
        &self,
        cmd: &LogEntry<Self::Command>,
        state: &Self::StateGiven,
    ) -> Result<(), Self::Error> {
        if state.quote_balance.available() < cmd.amount.into() {
            return Err(WithdrawQuoteError::InsufficientQuoteBalance);
        }

        Ok(())
    }

    fn compute_state_changed_only_into_unchecked<'a>(
        &self,
        _arena: &'a common_entity::Bump,
        cmd: &LogEntry<Self::Command>,
        state: &Self::StateGiven,
        state_changed: &mut Self::StateChanged<'a>,
    ) -> Result<(), Self::Error> {
        state_changed
            .updated_quote_balance
            .reset_from(&state.quote_balance);
        state_changed
            .updated_quote_balance
            .transition_from_metadata(
                &state.quote_balance,
                cmd.metadata(),
                BalanceV2Command::DebitAvailable {
                    amount: cmd.amount.into(),
                },
            )
            .map_err(map_balance_error)
    }
}

impl WithdrawQuoteUseCase {
    pub const fn role(&self) -> &'static str {
        "Treasury"
    }
}
fn map_balance_error(error: BalanceV2Error) -> WithdrawQuoteError {
    match error {
        BalanceV2Error::InvalidAmount => WithdrawQuoteError::InvalidAmount,
        BalanceV2Error::InsufficientAvailableBalance => {
            WithdrawQuoteError::InsufficientQuoteBalance
        }
        BalanceV2Error::Replay(_)
        | BalanceV2Error::ArithmeticOverflow
        | BalanceV2Error::InsufficientFrozenBalance
        | BalanceV2Error::BalanceClosed
        | BalanceV2Error::CannotCloseNonZeroBalance
        | BalanceV2Error::StaleLsn { .. } => WithdrawQuoteError::ArithmeticOverflow,
    }
}
