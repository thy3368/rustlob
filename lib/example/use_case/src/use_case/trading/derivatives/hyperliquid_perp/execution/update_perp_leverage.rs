use common_entity::{
    EntityError, LogEntry, LogEntryMetadata, LogEntrySequencer, ReplayableChanges,
    ReplayableDomainEvent, TrackDiff, UpdatedEntityPair, UseCaseV3,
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
    #[error(transparent)]
    Replay(#[from] EntityError),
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
    pub events: Vec<ReplayableDomainEvent>,
}

impl common_entity::ReplayableEntityChanged for UpdateHyperliquidPerpLeverageChanges {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEvent> {
        self.events.iter().collect()
    }
}

impl UpdateHyperliquidPerpLeverageChanges {
    pub fn preallocated(position: PerpPositionV3) -> Self {
        let mut event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
        event
            .field_changes
            .reserve(PerpPositionV3::MAX_FIELD_CHANGES);
        Self {
            changed_position: UpdatedEntityPair::new(position.clone(), position),
            events: vec![event],
        }
    }
}

impl ReplayableChanges for UpdateHyperliquidPerpLeverageChanges {
    fn to_replayable_events(
        &self,
        metadata: &LogEntryMetadata,
    ) -> Result<Vec<ReplayableDomainEvent>, EntityError> {
        Ok(vec![self.changed_position.after.track_update_event_from(
            &self.changed_position.before,
            metadata,
        )?])
    }
}

impl common_entity::UseCaseV3Kernel for UpdateHyperliquidPerpLeverageUseCase {
    type Command = UpdateHyperliquidPerpLeverageCmd;
    type StateGiven = UpdateHyperliquidPerpLeverageState;
    type Error = UpdateHyperliquidPerpLeverageError;
    type StateChanged = UpdateHyperliquidPerpLeverageChanges;

    fn check_command_unchecked(&self, cmd: &LogEntry<Self::Command>) -> Result<(), Self::Error> {
        if cmd.leverage <= Decimal::ZERO {
            return Err(UpdateHyperliquidPerpLeverageError::InvalidLeverage);
        }
        Ok(())
    }

    fn validate_state_given_unchecked(
        &self,
        cmd: &LogEntry<Self::Command>,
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

    fn compute_state_changed_only_into_unchecked(
        &self,
        cmd: &LogEntry<Self::Command>,
        state: &Self::StateGiven,
        state_changed: &mut Self::StateChanged,
    ) -> Result<(), Self::Error> {
        state_changed
            .changed_position
            .before
            .clone_from(&state.position);
        state_changed.events[0].field_changes.clear();
        crate::support::transition_fsm_with_event(
            &state.position,
            LogEntrySequencer::derive_at(
                cmd,
                0,
                PerpPositionV3Event::LeverageUpdated {
                    leverage: cmd.leverage,
                    margin_mode: cmd.margin_mode,
                    logical_ts: cmd.logical_ts(),
                    lsn: cmd.lsn(),
                },
            ),
            &mut state_changed.changed_position.after,
            &mut state_changed.events[0],
        )
        .map_err(map_position_error)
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
