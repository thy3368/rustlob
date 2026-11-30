use common_entity::fsm_v2::Fsm as FsmV2;
use common_entity::{
    Entity, EntityError, LogEntry, LogEntrySequencer, ReplayableChanges, ReplayableDomainEvent,
    Shard, TrackDiff, UpdatedEntityPair, UseCaseV3,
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
}

impl ReplayableChanges for WithdrawQuoteChanges {
    fn to_replayable_events(
        &self,
        metadata: common_entity::ReplayEventMetadata,
    ) -> Result<Vec<ReplayableDomainEvent>, EntityError> {
        Ok(vec![
            self.updated_quote_balance
                .after
                .track_update_event_from(&self.updated_quote_balance.before, metadata)?,
        ])
    }
}

impl common_entity::ReplayableEntityChanges for WithdrawQuoteChanges {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEvent> {
        self.updated_quote_balance
            .after
            .replay_events()
            .iter()
            .collect()
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct WithdrawQuoteUseCase;

impl UseCaseV3 for WithdrawQuoteUseCase {
    type Command = LogEntry<WithdrawQuoteCmd>;
    type StateGiven = WithdrawQuoteState;
    type Error = WithdrawQuoteError;
    type StateChanged = WithdrawQuoteChanges;

    fn check_command(&self, cmd: &Self::Command) -> Result<(), Self::Error> {
        if cmd.amount == 0 {
            return Err(WithdrawQuoteError::InvalidAmount);
        }

        Ok(())
    }

    fn validate_state_given(
        &self,
        cmd: &Self::Command,
        state: &Self::StateGiven,
    ) -> Result<(), Self::Error> {
        if state.quote_balance.available() < cmd.amount.into() {
            return Err(WithdrawQuoteError::InsufficientQuoteBalance);
        }

        Ok(())
    }

    fn compute_state_changed_only(
        &self,
        cmd: &Self::Command,
        state: &Self::StateGiven,
    ) -> Result<Self::StateChanged, Self::Error> {
        let quote_balance_before = state.quote_balance.clone();
        let command = LogEntrySequencer::from_metadata_with_topic(
            quote_balance_before.topic(),
            quote_balance_before.partition(),
            cmd.lsn(),
            cmd.logical_ts(),
            cmd.client_id(),
            cmd.request_id(),
            quote_balance_before.party_id().to_string(),
            BalanceV2Command::DebitAvailable {
                amount: cmd.amount.into(),
            },
        );
        let quote_balance_after =
            FsmV2::transition(&quote_balance_before, command).map_err(map_balance_error)?;

        Ok(WithdrawQuoteChanges {
            updated_quote_balance: UpdatedEntityPair {
                before: quote_balance_before,
                after: quote_balance_after,
            },
        })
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

#[cfg(test)]
mod tests {
    use example_core_entity::PartyId;

    use super::*;
    use crate::use_case::support::field_as_u64;

    fn event_field<'a>(
        event: &'a common_entity::ReplayableDomainEvent,
        field_name: &str,
    ) -> Option<&'a str> {
        event.field_changes.iter().find_map(|change| {
            if change.field_name_as_str().ok() != Some(field_name) {
                return None;
            }
            std::str::from_utf8(change.new_value_bytes()).ok()
        })
    }

    fn sample_state() -> WithdrawQuoteState {
        WithdrawQuoteState {
            quote_balance: BalanceV2::new(
                PartyId::from("trader-1"),
                common_entity::stable_string_entity_id("trader-1"),
                common_entity::stable_string_entity_id("USDT"),
                1_000_u64,
                50_u64,
                3,
                0,
            ),
        }
    }

    #[test]
    fn role_is_treasury() {
        let use_case = WithdrawQuoteUseCase;
        assert_eq!(use_case.role(), "Treasury");
    }

    #[test]
    fn pre_check_rejects_zero_amount() {
        let use_case = WithdrawQuoteUseCase;
        let result = use_case.check_command(&common_entity::LogEntrySequencer::from_metadata(
            1,
            1,
            1,
            1,
            "trader-1".to_owned(),
            WithdrawQuoteCmd {
                party_id: "trader-1".to_string(),
                amount: 0,
            },
        ));

        assert_eq!(result, Err(WithdrawQuoteError::InvalidAmount));
    }

    #[test]
    fn validate_against_state_rejects_insufficient_balance() {
        let use_case = WithdrawQuoteUseCase;
        let command = common_entity::LogEntrySequencer::from_metadata(
            1,
            1,
            1,
            1,
            "trader-1".to_owned(),
            WithdrawQuoteCmd {
                party_id: "trader-1".to_string(),
                amount: 2_000,
            },
        );
        let result = use_case.validate_state_given(&command, &sample_state());

        assert_eq!(result, Err(WithdrawQuoteError::InsufficientQuoteBalance));
    }

    #[test]
    fn compute_replayable_events_updates_available_quote() -> Result<(), WithdrawQuoteError> {
        let use_case = WithdrawQuoteUseCase;
        let command = common_entity::LogEntrySequencer::from_metadata(
            5,
            1,
            1,
            1,
            "trader-1".to_owned(),
            WithdrawQuoteCmd {
                party_id: "trader-1".to_string(),
                amount: 200,
            },
        );
        let changes = use_case.compute_state_changed(&command, &sample_state())?;
        let events = changes
            .to_replayable_events(common_entity::ReplayEventMetadata::new(0, 0, 2, 0, 2))
            .map_err(|_| WithdrawQuoteError::ArithmeticOverflow)?;

        assert_eq!(events.len(), 1);
        assert!(events[0].is_updated());
        assert_eq!(event_field(&events[0], "account_id"), None);
        assert_eq!(event_field(&events[0], "coin_idx"), None);
        assert_eq!(field_as_u64(&events[0], "available"), Some(800));
        assert_eq!(field_as_u64(&events[0], "frozen"), None);
        assert_eq!(changes.updated_quote_balance.after.available(), 800.into());

        Ok(())
    }
}
