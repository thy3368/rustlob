use common_entity::{
    Entity, EntityError, LogEntry, LogEntryMetadata, LogEntrySequencer, ReplayableChanges,
    ReplayableDomainEvent, TrackDiff, UpdatedEntityPair, UseCaseV3,
};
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
pub struct DepositQuoteChanges {
    pub updated_quote_balance: UpdatedEntityPair<BalanceV2>,
    pub events: Vec<ReplayableDomainEvent>,
}

impl ReplayableChanges for DepositQuoteChanges {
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

impl common_entity::ReplayableEntityChanged for DepositQuoteChanges {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEvent> {
        self.events.iter().collect()
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct DepositQuoteUseCase;

impl common_entity::UseCaseV3Kernel for DepositQuoteUseCase {
    type Command = DepositQuoteCmd;
    type StateGiven = DepositQuoteState;
    type Error = DepositQuoteError;
    type StateChanged = DepositQuoteChanges;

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

    fn compute_state_changed_only_into_unchecked(
        &self,
        cmd: &LogEntry<Self::Command>,
        state: &Self::StateGiven,
        state_changed: &mut Self::StateChanged,
    ) -> Result<(), Self::Error> {
        let changed = (|| -> Result<Self::StateChanged, Self::Error> {
            let quote_balance_before = state.quote_balance.clone();
            let command = LogEntrySequencer::from_metadata_with_topic(
                0,
                quote_balance_before.partition(),
                cmd.lsn(),
                cmd.logical_ts(),
                cmd.request_id(),
                quote_balance_before.party_id().to_string(),
                BalanceV2Command::CreditAvailable {
                    amount: cmd.amount.into(),
                },
            );
            let mut quote_balance_after = quote_balance_before.clone();
            let mut event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
            event.field_changes.reserve(BalanceV2::MAX_FIELD_CHANGES);
            crate::support::transition_fsm_with_event(
                &quote_balance_before,
                command,
                &mut quote_balance_after,
                &mut event,
            )
            .map_err(map_balance_error)?;

            Ok(DepositQuoteChanges {
                updated_quote_balance: UpdatedEntityPair {
                    before: quote_balance_before,
                    after: quote_balance_after,
                },
                events: vec![event],
            })
        })()?;
        *state_changed = changed;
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
