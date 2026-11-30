use common_entity::fsm_v2::Fsm as FsmV2;
use common_entity::{
    Entity, EntityError, LogEntry, LogEntrySequencer, ReplayableChanges, ReplayableDomainEvent,
    Shard, TrackDiff, UpdatedEntityPair, UseCaseV3,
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
}

impl ReplayableChanges for DepositQuoteChanges {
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

impl common_entity::ReplayableEntityChanges for DepositQuoteChanges {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEvent> {
        self.updated_quote_balance
            .after
            .replay_events()
            .iter()
            .collect()
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct DepositQuoteUseCase;

impl UseCaseV3 for DepositQuoteUseCase {
    type Command = LogEntry<DepositQuoteCmd>;
    type StateGiven = DepositQuoteState;
    type Error = DepositQuoteError;
    type StateChanged = DepositQuoteChanges;

    fn check_command(&self, cmd: &Self::Command) -> Result<(), Self::Error> {
        if cmd.amount == 0 {
            return Err(DepositQuoteError::InvalidAmount);
        }

        Ok(())
    }

    fn validate_state_given(
        &self,
        _cmd: &Self::Command,
        _state: &Self::StateGiven,
    ) -> Result<(), Self::Error> {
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
            BalanceV2Command::CreditAvailable {
                amount: cmd.amount.into(),
            },
        );
        let quote_balance_after =
            FsmV2::transition(&quote_balance_before, command).map_err(map_balance_error)?;

        Ok(DepositQuoteChanges {
            updated_quote_balance: UpdatedEntityPair {
                before: quote_balance_before,
                after: quote_balance_after,
            },
        })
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

    fn sample_state() -> DepositQuoteState {
        DepositQuoteState {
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
        let use_case = DepositQuoteUseCase;
        assert_eq!(use_case.role(), "Treasury");
    }

    #[test]
    fn pre_check_rejects_zero_amount() {
        let use_case = DepositQuoteUseCase;
        let result = use_case.check_command(&common_entity::LogEntrySequencer::from_metadata(
            1,
            1,
            1,
            1,
            "trader-1".to_owned(),
            DepositQuoteCmd {
                party_id: "trader-1".to_string(),
                amount: 0,
            },
        ));

        assert_eq!(result, Err(DepositQuoteError::InvalidAmount));
    }

    #[test]
    fn compute_replayable_events_updates_available_quote() -> Result<(), DepositQuoteError> {
        let use_case = DepositQuoteUseCase;
        let command = common_entity::LogEntrySequencer::from_metadata(
            5,
            1,
            1,
            1,
            "trader-1".to_owned(),
            DepositQuoteCmd {
                party_id: "trader-1".to_string(),
                amount: 200,
            },
        );
        let changes = use_case.compute_state_changed(&command, &sample_state())?;
        let events = changes
            .to_replayable_events(common_entity::ReplayEventMetadata::new(0, 0, 2, 0, 2))
            .map_err(|_| DepositQuoteError::ArithmeticOverflow)?;

        assert_eq!(events.len(), 1);
        assert!(events[0].is_updated());
        assert_eq!(event_field(&events[0], "account_id"), None);
        assert_eq!(event_field(&events[0], "coin_idx"), None);
        assert_eq!(field_as_u64(&events[0], "available"), Some(1_200));
        assert_eq!(field_as_u64(&events[0], "frozen"), None);
        assert_eq!(
            changes.updated_quote_balance.after.available(),
            1_200.into()
        );

        Ok(())
    }
}
