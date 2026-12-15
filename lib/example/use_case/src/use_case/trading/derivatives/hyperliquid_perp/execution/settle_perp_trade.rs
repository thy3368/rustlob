use std::collections::BTreeMap;

use common_entity::fsm_v2::Fsm;
use common_entity::{
    EntityError, LogEntry, LogEntrySequencer, ReplayableChanges, ReplayableDomainEvent, TrackDiff,
    UpdatedEntityPair, UseCaseV3,
};
use rust_decimal::Decimal;
use thiserror::Error;

use crate::entity::{
    BalanceV2, BalanceV2Command, BalanceV2Error, PartyId, PerpPositionV3, PerpPositionV3Error,
    PerpPositionV3Event, PerpTradeV3, PerpTradeV3Error, PerpTradeV3Event, PerpTradeV3State,
};
use crate::support::transition_balance;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettleHyperliquidPerpTradeCmd {
    pub operator: PartyId,
    pub settlement_batch_id: u64,
    pub trade_ids: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettleHyperliquidPerpTradeState {
    pub trades: Vec<PerpTradeV3>,
    pub positions: Vec<PerpPositionV3>,
    pub margin_balances: Vec<BalanceV2>,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SettleHyperliquidPerpTradeError {
    #[error("settlement batch id must be non-zero")]
    InvalidSettlementBatchId,
    #[error("trade ids must not be empty")]
    EmptyTradeIds,
    #[error("trade ids do not match loaded trades")]
    TradeIdsMismatch,
    #[error("trade was already settled")]
    TradeAlreadySettled,
    #[error("position slot was not found or mismatched")]
    PositionMismatch,
    #[error("margin balance was not found")]
    MarginBalanceNotFound,
    #[error("insufficient available margin")]
    InsufficientAvailableMargin,
    #[error("arithmetic overflow while settling trades")]
    ArithmeticOverflow,
    #[error("trade settlement failed: {0}")]
    TradeSettlement(PerpTradeV3Error),
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SettleHyperliquidPerpTradeUseCase;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettleHyperliquidPerpTradeChanges {
    pub changed_positions: Vec<UpdatedEntityPair<PerpPositionV3>>,
    pub changed_margin_balances: Vec<UpdatedEntityPair<BalanceV2>>,
    pub changed_trades: Vec<UpdatedEntityPair<PerpTradeV3>>,
}

impl common_entity::ReplayableEntityChanged for SettleHyperliquidPerpTradeChanges {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEvent> {
        self.changed_positions
            .iter()
            .flat_map(|pair| common_entity::Entity::replay_events(&pair.after))
            .chain(
                self.changed_margin_balances
                    .iter()
                    .flat_map(|pair| common_entity::Entity::replay_events(&pair.after)),
            )
            .chain(
                self.changed_trades
                    .iter()
                    .flat_map(|pair| common_entity::Entity::replay_events(&pair.after)),
            )
            .collect()
    }
}

impl ReplayableChanges for SettleHyperliquidPerpTradeChanges {
    fn to_replayable_events(
        &self,
        topic: u8,
        partition: u8,
        lsn: u64,
        command_index: u32,
        logical_ts: u64,
    ) -> Result<Vec<ReplayableDomainEvent>, EntityError> {
        let mut events = Vec::with_capacity(
            self.changed_positions.len()
                + self.changed_margin_balances.len()
                + self.changed_trades.len(),
        );
        for pair in &self.changed_positions {
            if pair.before.version() == 0 && pair.before.is_flat() {
                events.push(pair.after.track_create_event(
                    topic,
                    partition,
                    lsn,
                    command_index,
                    logical_ts,
                )?);
            } else {
                events.push(pair.after.track_update_event_from(
                    &pair.before,
                    topic,
                    partition,
                    lsn,
                    command_index,
                    logical_ts,
                )?);
            }
        }
        for pair in &self.changed_margin_balances {
            events.push(pair.after.track_update_event_from(
                &pair.before,
                topic,
                partition,
                lsn,
                command_index,
                logical_ts,
            )?);
        }
        for pair in &self.changed_trades {
            events.push(pair.after.track_update_event_from(
                &pair.before,
                topic,
                partition,
                lsn,
                command_index,
                logical_ts,
            )?);
        }
        Ok(events)
    }
}

impl UseCaseV3 for SettleHyperliquidPerpTradeUseCase {
    type Command = LogEntry<SettleHyperliquidPerpTradeCmd>;
    type StateGiven = SettleHyperliquidPerpTradeState;
    type Error = SettleHyperliquidPerpTradeError;
    type StateChanged = SettleHyperliquidPerpTradeChanges;

    fn check_command(&self, cmd: &Self::Command) -> Result<(), Self::Error> {
        if cmd.settlement_batch_id == 0 {
            return Err(SettleHyperliquidPerpTradeError::InvalidSettlementBatchId);
        }
        if cmd.trade_ids.is_empty() {
            return Err(SettleHyperliquidPerpTradeError::EmptyTradeIds);
        }
        Ok(())
    }

    fn validate_state_given(
        &self,
        cmd: &Self::Command,
        state: &Self::StateGiven,
    ) -> Result<(), Self::Error> {
        if cmd.trade_ids.len() != state.trades.len()
            || cmd
                .trade_ids
                .iter()
                .zip(&state.trades)
                .any(|(id, trade)| *id != trade.trade_base.trade_id)
        {
            return Err(SettleHyperliquidPerpTradeError::TradeIdsMismatch);
        }
        if state
            .trades
            .iter()
            .any(|trade| trade.state == PerpTradeV3State::Settled)
        {
            return Err(SettleHyperliquidPerpTradeError::TradeAlreadySettled);
        }
        derive_changes(cmd, state).map(|_| ())
    }

    fn compute_state_changed_only(
        &self,
        cmd: &Self::Command,
        state: &Self::StateGiven,
    ) -> Result<Self::StateChanged, Self::Error> {
        derive_changes(cmd, state)
    }
}

fn derive_changes(
    cmd: &LogEntry<SettleHyperliquidPerpTradeCmd>,
    state: &SettleHyperliquidPerpTradeState,
) -> Result<SettleHyperliquidPerpTradeChanges, SettleHyperliquidPerpTradeError> {
    let mut positions: BTreeMap<(PartyId, u32), PerpPositionV3> = state
        .positions
        .iter()
        .cloned()
        .map(|position| {
            (
                (position.party_id().clone(), position.coin().index()),
                position,
            )
        })
        .collect();
    let mut balance_deltas: BTreeMap<PartyId, Decimal> = BTreeMap::new();
    let mut changed_positions = Vec::with_capacity(state.trades.len() * 2);
    let mut changed_trades = Vec::with_capacity(state.trades.len());

    for trade in &state.trades {
        let mut start_positions = [Decimal::ZERO; 2];
        let mut closed_pnls = [Decimal::ZERO; 2];
        for (index, (user, fee)) in [
            (
                trade.trade_base.taker_party.clone(),
                trade.trade_base.taker_fee,
            ),
            (
                trade.trade_base.maker_party.clone(),
                trade.trade_base.maker_fee,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let key = (user.clone(), trade.trade_base.symbol.base.index());
            let before = positions
                .get(&key)
                .cloned()
                .ok_or(SettleHyperliquidPerpTradeError::PositionMismatch)?;
            start_positions[index] = before.signed_size();
            let pnl_before = before.realized_pnl();
            let command = LogEntrySequencer::derive_at(
                cmd,
                u32::try_from(changed_positions.len())
                    .map_err(|_| SettleHyperliquidPerpTradeError::ArithmeticOverflow)?,
                PerpPositionV3Event::TradeFilled {
                    trade: trade.clone(),
                    logical_ts: cmd.logical_ts(),
                    lsn: cmd.lsn(),
                },
            );
            let after = Fsm::transition(&before, command).map_err(map_position_error)?;
            let closed_pnl = after.realized_pnl() - pnl_before;
            closed_pnls[index] = closed_pnl;
            positions.insert(key, after.clone());
            changed_positions.push(UpdatedEntityPair { before, after });

            let delta = closed_pnl
                .checked_sub(fee)
                .ok_or(SettleHyperliquidPerpTradeError::ArithmeticOverflow)?;
            let total = balance_deltas.entry(user).or_default();
            *total = total
                .checked_add(delta)
                .ok_or(SettleHyperliquidPerpTradeError::ArithmeticOverflow)?;
        }

        let before = trade.clone();
        let command = LogEntrySequencer::derive_at(
            cmd,
            u32::try_from(changed_positions.len() + changed_trades.len())
                .map_err(|_| SettleHyperliquidPerpTradeError::ArithmeticOverflow)?,
            PerpTradeV3Event::Settle {
                taker_start_position: start_positions[0],
                maker_start_position: start_positions[1],
                taker_closed_pnl: closed_pnls[0],
                maker_closed_pnl: closed_pnls[1],
                timestamp: cmd.logical_ts(),
                lsn: cmd.lsn(),
            },
        );
        let after = Fsm::transition(&before, command).map_err(map_trade_error)?;
        changed_trades.push(UpdatedEntityPair { before, after });
    }

    let mut changed_margin_balances = Vec::with_capacity(balance_deltas.len());
    for (party_id, delta) in balance_deltas {
        if delta.is_zero() {
            continue;
        }
        let before = state
            .margin_balances
            .iter()
            .find(|balance| balance.party_id() == &party_id)
            .cloned()
            .ok_or(SettleHyperliquidPerpTradeError::MarginBalanceNotFound)?;
        let event = if delta.is_sign_positive() {
            BalanceV2Command::CreditAvailable { amount: delta }
        } else {
            BalanceV2Command::DebitAvailable {
                amount: delta.abs(),
            }
        };
        let after = transition_balance(&before, cmd.lsn(), cmd.logical_ts(), event)
            .map_err(map_balance_error)?;
        changed_margin_balances.push(UpdatedEntityPair { before, after });
    }

    Ok(SettleHyperliquidPerpTradeChanges {
        changed_positions,
        changed_margin_balances,
        changed_trades,
    })
}

fn map_position_error(_: PerpPositionV3Error) -> SettleHyperliquidPerpTradeError {
    SettleHyperliquidPerpTradeError::PositionMismatch
}

fn map_trade_error(error: PerpTradeV3Error) -> SettleHyperliquidPerpTradeError {
    match error {
        PerpTradeV3Error::AlreadySettled => SettleHyperliquidPerpTradeError::TradeAlreadySettled,
        other => SettleHyperliquidPerpTradeError::TradeSettlement(other),
    }
}

fn map_balance_error(error: BalanceV2Error) -> SettleHyperliquidPerpTradeError {
    match error {
        BalanceV2Error::InsufficientAvailableBalance => {
            SettleHyperliquidPerpTradeError::InsufficientAvailableMargin
        }
        _ => SettleHyperliquidPerpTradeError::ArithmeticOverflow,
    }
}
