use common_entity::fsm_v2::Fsm;
use common_entity::{LogEntry, LogEntrySequencer, UseCaseV3};
use example_core_entity::spot::spot_order_v7::SpotOrderV7;
use example_core_entity::{
    BalanceV2, BalanceV2Command, BalanceV2Error, SpotAmountConversionError, SpotOrderStatus,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FreezeSpotOrderV2Cmd {
    pub order_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreezeSpotOrderV2State {
    pub order: SpotOrderV7,
    pub balance: BalanceV2,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreezeSpotOrderV2AfterChanges {
    pub balance_after: BalanceV2,
}

impl common_entity::ReplayableEntityChanged for FreezeSpotOrderV2AfterChanges {
    fn replayable_events(&self) -> Vec<&common_entity::ReplayableDomainEvent> {
        common_entity::Entity::replay_events(&self.balance_after)
            .iter()
            .collect()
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
    #[error("replay event buffer is unavailable")]
    ReplayEventBufferUnavailable,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Freeze4SpotOrderV2UseCase;

impl UseCaseV3 for Freeze4SpotOrderV2UseCase {
    type Command = FreezeSpotOrderV2Cmd;
    type StateGiven = FreezeSpotOrderV2State;
    type Error = FreezeSpotOrderV2Error;
    type StateChanged = FreezeSpotOrderV2AfterChanges;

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
        let replay_event = state_changed
            .balance_after
            .take_transition_event_buffer()
            .ok_or(FreezeSpotOrderV2Error::ReplayEventBufferUnavailable)?;
        let balance_command = LogEntrySequencer::from_metadata_with_topic(
            0,
            given_state.balance.partition(),
            cmd.lsn(),
            cmd.logical_ts(),
            0,
            String::new(),
            BalanceV2Command::Freeze {
                amount: requirement.amount(),
            },
        );
        given_state
            .balance
            .transition_into(
                balance_command,
                &mut state_changed.balance_after,
                replay_event,
            )
            .map_err(Into::into)
    }
}
