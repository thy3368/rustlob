use common_entity::{LogEntry, LogEntrySequencer, ReplayableDomainEvent, TrackDiff, UseCaseV3};
use example_core_entity::spot::spot_order_v7::SpotOrderV7;
use example_core_entity::{
    BalanceV2, BalanceV2Command, BalanceV2Error, SpotAmountConversionError, SpotOrderStatus,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::support::transition_balance;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct UnFreezeSpotOrderV2Cmd {
    pub order_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnFreezeSpotOrderV2State {
    pub order: SpotOrderV7,
    pub balance: BalanceV2,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnFreezeSpotOrderV2AfterChanges {
    pub balance_after: BalanceV2,
    pub event: ReplayableDomainEvent,
}

impl common_entity::ReplayableEntityChanged for UnFreezeSpotOrderV2AfterChanges {
    fn replayable_events(&self) -> Vec<&common_entity::ReplayableDomainEvent> {
        vec![&self.event]
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum FreezeSpotOrderV2Error {
    #[error("order id must be greater than zero")]
    InvalidOrderId,
    #[error("command order id does not match the loaded order")]
    OrderIdMismatch,
    #[error("only pending orders can be frozen")]
    OrderNotPending,
    #[error("balance party does not match order owner")]
    PartyMismatch,
    #[error("balance asset does not match the order freeze asset")]
    AssetMismatch,
    #[error(transparent)]
    FreezeRequirement(#[from] SpotAmountConversionError),
    #[error(transparent)]
    BalanceV2(#[from] BalanceV2Error),
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Freeze4SpotOrderV2UseCase;

impl UseCaseV3 for Freeze4SpotOrderV2UseCase {
    type Command = UnFreezeSpotOrderV2Cmd;
    type StateGiven = UnFreezeSpotOrderV2State;
    type Error = FreezeSpotOrderV2Error;
    type StateChanged = UnFreezeSpotOrderV2AfterChanges;

    fn check_command(&self, cmd: &LogEntry<Self::Command>) -> Result<(), Self::Error> {
        if cmd.order_id == 0 {
            return Err(FreezeSpotOrderV2Error::InvalidOrderId);
        }
        Ok(())
    }

    fn validate_state_given(
        &self,
        cmd: &LogEntry<Self::Command>,
        given_state: &Self::StateGiven,
    ) -> Result<(), Self::Error> {
        let order = given_state.order.order_base();
        if cmd.order_id != order.order_id {
            return Err(FreezeSpotOrderV2Error::OrderIdMismatch);
        }
        if given_state.order.status() != SpotOrderStatus::Pending {
            return Err(FreezeSpotOrderV2Error::OrderNotPending);
        }
        if given_state.balance.party_id() != &order.owner {
            return Err(FreezeSpotOrderV2Error::PartyMismatch);
        }
        let requirement = given_state.order.taker_freeze_amount()?;
        if given_state.balance.coin_idx() != u64::from(requirement.currency().index()) {
            return Err(FreezeSpotOrderV2Error::AssetMismatch);
        }
        Ok(())
    }

    fn compute_state_changed_only_into(
        &self,
        cmd: &LogEntry<Self::Command>,
        given_state: &Self::StateGiven,
        state_changed: &mut Self::StateChanged,
    ) -> Result<(), Self::Error> {
        let requirement = given_state.order.taker_freeze_amount()?;
        let command = LogEntrySequencer::from_metadata_with_topic(
            0,
            given_state.balance.partition(),
            cmd.lsn(),
            cmd.logical_ts(),
            0,
            given_state.balance.party_id().to_string(),
            BalanceV2Command::Freeze {
                amount: requirement.amount(),
            },
        );
        let (balance_after, event) =
            crate::support::transition_fsm_with_event(&given_state.balance, command)?;
        *state_changed = UnFreezeSpotOrderV2AfterChanges {
            balance_after,
            event,
        };
        Ok(())
    }
}
