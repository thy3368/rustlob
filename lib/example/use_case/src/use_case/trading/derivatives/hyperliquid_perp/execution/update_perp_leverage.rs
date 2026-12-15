use common_entity::fsm_v2::Fsm;
use common_entity::{
    EntityError, LogEntry, LogEntrySequencer, ReplayableChanges, ReplayableDomainEvent, TrackDiff,
    UpdatedEntityPair, UseCaseV3,
};
use rust_decimal::Decimal;
use thiserror::Error;

use crate::entity::account::symbol::Symbol;
use crate::entity::{
    MarginModeV3, PartyId, PerpPositionV3, PerpPositionV3Error, PerpPositionV3Event,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateHyperliquidPerpLeverageCmd {
    pub party_id: PartyId,
    pub symbol: Symbol,
    pub margin_mode: MarginModeV3,
    pub leverage: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateHyperliquidPerpLeverageState {
    pub position: PerpPositionV3,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum UpdateHyperliquidPerpLeverageError {
    #[error("leverage must be greater than zero")]
    InvalidLeverage,
    #[error("position does not match command user or symbol")]
    PositionMismatch,
    #[error("position margin mode does not match command")]
    MarginModeMismatch,
    #[error("isolated position has no valid isolated margin configuration")]
    InvalidIsolatedConfiguration,
    #[error("arithmetic overflow while updating leverage")]
    ArithmeticOverflow,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct UpdateHyperliquidPerpLeverageUseCase;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateHyperliquidPerpLeverageChanges {
    pub changed_position: UpdatedEntityPair<PerpPositionV3>,
}

impl common_entity::ReplayableEntityChanged for UpdateHyperliquidPerpLeverageChanges {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEvent> {
        common_entity::Entity::replay_events(&self.changed_position.after)
            .iter()
            .collect()
    }
}

impl ReplayableChanges for UpdateHyperliquidPerpLeverageChanges {
    fn to_replayable_events(
        &self,
        topic: u8,
        partition: u8,
        lsn: u64,
        command_index: u32,
        logical_ts: u64,
    ) -> Result<Vec<ReplayableDomainEvent>, EntityError> {
        Ok(vec![self.changed_position.after.track_update_event_from(
            &self.changed_position.before,
            topic,
            partition,
            lsn,
            command_index,
            logical_ts,
        )?])
    }
}

impl UseCaseV3 for UpdateHyperliquidPerpLeverageUseCase {
    type Command = LogEntry<UpdateHyperliquidPerpLeverageCmd>;
    type StateGiven = UpdateHyperliquidPerpLeverageState;
    type Error = UpdateHyperliquidPerpLeverageError;
    type StateChanged = UpdateHyperliquidPerpLeverageChanges;

    fn check_command(&self, cmd: &Self::Command) -> Result<(), Self::Error> {
        if cmd.leverage <= Decimal::ZERO {
            return Err(UpdateHyperliquidPerpLeverageError::InvalidLeverage);
        }
        Ok(())
    }

    fn validate_state_given(
        &self,
        cmd: &Self::Command,
        state: &Self::StateGiven,
    ) -> Result<(), Self::Error> {
        if state.position.party_id() != &cmd.party_id || state.position.coin() != cmd.symbol.base {
            return Err(UpdateHyperliquidPerpLeverageError::PositionMismatch);
        }
        if state.position.margin_mode() != cmd.margin_mode {
            return Err(UpdateHyperliquidPerpLeverageError::MarginModeMismatch);
        }
        if cmd.margin_mode == MarginModeV3::Isolated && state.position.isolated_margin().is_none() {
            return Err(UpdateHyperliquidPerpLeverageError::InvalidIsolatedConfiguration);
        }
        Ok(())
    }

    fn compute_state_changed_only(
        &self,
        cmd: &Self::Command,
        state: &Self::StateGiven,
    ) -> Result<Self::StateChanged, Self::Error> {
        let before = state.position.clone();
        let command = LogEntrySequencer::derive_at(
            cmd,
            0,
            PerpPositionV3Event::LeverageUpdated {
                leverage: cmd.leverage,
                margin_mode: cmd.margin_mode,
                logical_ts: cmd.logical_ts(),
                lsn: cmd.lsn(),
            },
        );
        let after = Fsm::transition(&before, command).map_err(map_position_error)?;
        Ok(UpdateHyperliquidPerpLeverageChanges {
            changed_position: UpdatedEntityPair { before, after },
        })
    }
}

fn map_position_error(error: PerpPositionV3Error) -> UpdateHyperliquidPerpLeverageError {
    match error {
        PerpPositionV3Error::InvalidLeverage => UpdateHyperliquidPerpLeverageError::InvalidLeverage,
        PerpPositionV3Error::InvalidMarginConfiguration
        | PerpPositionV3Error::InvalidIsolatedMargin => {
            UpdateHyperliquidPerpLeverageError::InvalidIsolatedConfiguration
        }
        PerpPositionV3Error::ArithmeticOverflow => {
            UpdateHyperliquidPerpLeverageError::ArithmeticOverflow
        }
        PerpPositionV3Error::Replay(_)
        | PerpPositionV3Error::InvalidQuantity
        | PerpPositionV3Error::InvalidPrice
        | PerpPositionV3Error::InvalidState
        | PerpPositionV3Error::FundingUserMismatch
        | PerpPositionV3Error::FundingCoinMismatch
        | PerpPositionV3Error::InvalidFundingSettlementTime
        | PerpPositionV3Error::StaleLsn { .. } => {
            UpdateHyperliquidPerpLeverageError::PositionMismatch
        }
    }
}
