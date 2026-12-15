use common_entity::{
    Entity, EntityError, LogEntry, LogEntryMetadata, LogEntrySequencer, ReplayableChanges,
    ReplayableDomainEvent, TrackDiff, UpdatedEntityPair, UseCaseV3,
};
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
pub struct WithdrawQuoteChanges {
    pub updated_quote_balance: UpdatedEntityPair<BalanceV2>,
    pub events: Vec<ReplayableDomainEvent>,
}

impl ReplayableChanges for WithdrawQuoteChanges {
    fn to_replayable_events(
        &self,
        metadata: &LogEntryMetadata,
    ) -> Result<Vec<ReplayableDomainEvent>, EntityError> {
        Ok(vec![
            self.updated_quote_balance
                .after
                .track_update_event_from(&self.updated_quote_balance.before, metadata)?,
        ])
    }
}

impl common_entity::ReplayableEntityChanged for WithdrawQuoteChanges {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEvent> {
        self.events.iter().collect()
    }
}

impl WithdrawQuoteChanges {
    pub fn preallocated(balance: BalanceV2) -> Self {
        let mut event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
        event.field_changes.reserve(BalanceV2::MAX_FIELD_CHANGES);
        Self {
            updated_quote_balance: UpdatedEntityPair::new(balance.clone(), balance),
            events: vec![event],
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct WithdrawQuoteUseCase;

impl common_entity::UseCaseV3Kernel for WithdrawQuoteUseCase {
    type Command = WithdrawQuoteCmd;
    type StateGiven = WithdrawQuoteState;
    type Error = WithdrawQuoteError;
    type StateChanged = WithdrawQuoteChanges;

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

    fn compute_state_changed_only_into_unchecked(
        &self,
        cmd: &LogEntry<Self::Command>,
        state: &Self::StateGiven,
        state_changed: &mut Self::StateChanged,
    ) -> Result<(), Self::Error> {
        state_changed
            .updated_quote_balance
            .before
            .clone_from(&state.quote_balance);
        let command = LogEntrySequencer::from_metadata_with_topic(
            0,
            state.quote_balance.partition(),
            cmd.lsn(),
            cmd.logical_ts(),
            cmd.request_id(),
            String::new(),
            BalanceV2Command::DebitAvailable {
                amount: cmd.amount.into(),
            },
        );
        state_changed.events[0].field_changes.clear();
        crate::support::transition_fsm_with_event(
            &state.quote_balance,
            command,
            &mut state_changed.updated_quote_balance.after,
            &mut state_changed.events[0],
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
