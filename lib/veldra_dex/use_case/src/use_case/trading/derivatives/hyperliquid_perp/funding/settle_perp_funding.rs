use std::collections::HashSet;

use common_entity::{
    EntityError, EntityEventV7, LogEntry, ReplayableDomainEventV7, UpdatedEntityEvents,
};
use rust_decimal::Decimal;
use thiserror::Error;

use crate::account::symbol::Symbol;
use crate::entity::perp::fund::user_funding::UserFunding;
use crate::entity::perp::fund::user_funding_domain_service::{
    SettleHourError, SettleUserFundingBatchError, settle_hour, settle_user_funding_batch,
};
use crate::entity::{BalanceV2, FundingRate, MarginModeV3, PartyId, PerpPositionV3};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettleHyperliquidPerpFundingCmd {
    pub operator: PartyId,
    pub funding_batch_id: u64,
    pub funding_time: u64,
    pub settled_at: u64,
    pub symbol: Symbol,
    pub oracle_price: Decimal,
    pub funding_rate: FundingRate,
    pub position_ids: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettleHyperliquidPerpFundingState {
    pub positions: Vec<PerpPositionV3>,
    pub margin_balances: Vec<BalanceV2>,
    pub settled_position_ids: Vec<u64>,
    pub margin_mode: MarginModeV3,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SettleHyperliquidPerpFundingError {
    #[error(transparent)]
    Replay(#[from] EntityError),
    #[error("funding batch id must be non-zero")]
    InvalidFundingBatchId,
    #[error("position ids must not be empty")]
    EmptyPositionIds,
    #[error("oracle price must be greater than zero")]
    InvalidOraclePrice,
    #[error("settlement time must not precede funding time")]
    InvalidSettlementTime,
    #[error("position ids do not match loaded positions")]
    PositionIdsMismatch,
    #[error("funding settlement only supports cross margin")]
    UnsupportedMarginMode,
    #[error("position was already settled in this batch")]
    PositionAlreadySettled,
    #[error(transparent)]
    Generate(#[from] SettleHourError),
    #[error(transparent)]
    Settlement(#[from] SettleUserFundingBatchError),
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SettleHyperliquidPerpFundingUseCase;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettleHyperliquidPerpFundingChanges<'a> {
    pub created_fundings: bumpalo::collections::Vec<'a, UserFunding>,
    pub changed_positions: bumpalo::collections::Vec<'a, UpdatedEntityEvents<'a, PerpPositionV3>>,
    pub changed_margin_balances: bumpalo::collections::Vec<'a, UpdatedEntityEvents<'a, BalanceV2>>,
    pub events: bumpalo::collections::Vec<'a, ReplayableDomainEventV7<&'a common_entity::Bump>>,
}

impl<'a> common_entity::ReplayableEntityChanged for SettleHyperliquidPerpFundingChanges<'a> {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEventV7<&common_entity::Bump>> {
        self.events.iter().collect()
    }
}

impl common_entity::UseCaseV4Kernel for SettleHyperliquidPerpFundingUseCase {
    type Command = SettleHyperliquidPerpFundingCmd;
    type StateGiven = SettleHyperliquidPerpFundingState;
    type Error = SettleHyperliquidPerpFundingError;
    type StateChanged<'a> = SettleHyperliquidPerpFundingChanges<'a>;

    fn check_command_unchecked(&self, cmd: &LogEntry<Self::Command>) -> Result<(), Self::Error> {
        if cmd.funding_batch_id == 0 {
            return Err(SettleHyperliquidPerpFundingError::InvalidFundingBatchId);
        }
        if cmd.position_ids.is_empty() {
            return Err(SettleHyperliquidPerpFundingError::EmptyPositionIds);
        }
        if cmd.oracle_price <= Decimal::ZERO {
            return Err(SettleHyperliquidPerpFundingError::InvalidOraclePrice);
        }
        if cmd.settled_at < cmd.funding_time {
            return Err(SettleHyperliquidPerpFundingError::InvalidSettlementTime);
        }
        Ok(())
    }

    fn validate_state_given_unchecked(
        &self,
        cmd: &LogEntry<Self::Command>,
        state: &Self::StateGiven,
    ) -> Result<(), Self::Error> {
        if cmd.position_ids.len() != state.positions.len()
            || cmd
                .position_ids
                .iter()
                .zip(&state.positions)
                .any(|(id, position)| *id != position.position_id())
        {
            return Err(SettleHyperliquidPerpFundingError::PositionIdsMismatch);
        }
        if state.margin_mode != MarginModeV3::Cross
            || state
                .positions
                .iter()
                .any(|position| position.margin_mode() != MarginModeV3::Cross)
        {
            return Err(SettleHyperliquidPerpFundingError::UnsupportedMarginMode);
        }
        let settled: HashSet<u64> = state.settled_position_ids.iter().copied().collect();
        if cmd.position_ids.iter().any(|id| settled.contains(id)) {
            return Err(SettleHyperliquidPerpFundingError::PositionAlreadySettled);
        }
        Ok(())
    }

    fn compute_state_changed_unchecked<'a>(
        &self,
        arena: &'a common_entity::Bump,
        cmd: &LogEntry<Self::Command>,
        state: &Self::StateGiven,
    ) -> Result<Self::StateChanged<'a>, Self::Error> {
        let mut created_fundings =
            bumpalo::collections::Vec::with_capacity_in(state.positions.len(), arena);

        let mut changed_positions =
            bumpalo::collections::Vec::with_capacity_in(state.positions.len(), arena);

        let mut changed_margin_balances =
            bumpalo::collections::Vec::with_capacity_in(state.margin_balances.len(), arena);

        let fundings = self.generate_fundings(cmd, state)?;
        let output = settle_user_funding_batch(
            arena,
            &fundings,
            &state.positions,
            &state.margin_balances,
            cmd.settled_at,
            cmd.lsn(),
        )?;
        created_fundings.extend(
            output
                .changed_fundings
                .iter()
                .map(|change| change.after().clone()),
        );
        let mut events = bumpalo::collections::Vec::with_capacity_in(
            output.changed_fundings.len()
                + output.changed_positions.len()
                + output.changed_balances.len(),
            arena,
        );
        for funding in created_fundings.iter() {
            events.push(funding.create_event(arena, cmd.metadata())?);
        }
        for change in &output.changed_positions {
            events.extend(change.events().iter().cloned());
        }
        for change in &output.changed_balances {
            events.extend(change.events().iter().cloned());
        }
        changed_positions.extend(output.changed_positions);
        changed_margin_balances.extend(output.changed_balances);
        Ok(SettleHyperliquidPerpFundingChanges {
            created_fundings,
            changed_positions,
            changed_margin_balances,
            events,
        })
    }
}

impl SettleHyperliquidPerpFundingUseCase {
    fn generate_fundings(
        self,
        cmd: &LogEntry<SettleHyperliquidPerpFundingCmd>,
        state: &SettleHyperliquidPerpFundingState,
    ) -> Result<Vec<UserFunding>, SettleHyperliquidPerpFundingError> {
        Ok(settle_hour(
            cmd.symbol,
            cmd.funding_batch_id,
            cmd.funding_time,
            cmd.funding_rate,
            cmd.oracle_price,
            &state.positions,
            cmd.lsn(),
        )?)
    }
}
