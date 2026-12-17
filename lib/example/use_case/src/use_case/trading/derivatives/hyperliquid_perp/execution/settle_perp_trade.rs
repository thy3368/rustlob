use std::collections::BTreeMap;

use common_entity::fsm_v4::FsmV4;
use common_entity::{
    EntityError, EntityEventV7, LogEntry, LogEntrySequencer, ReplayableDomainEventV7,
    UpdatedEntityEvents,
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
    #[error(transparent)]
    Replay(#[from] EntityError),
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
pub struct SettleHyperliquidPerpTradeChanges<'a> {
    pub changed_positions: bumpalo::collections::Vec<'a, UpdatedEntityEvents<'a, PerpPositionV3>>,
    pub changed_margin_balances: bumpalo::collections::Vec<'a, UpdatedEntityEvents<'a, BalanceV2>>,
    pub changed_trades: bumpalo::collections::Vec<'a, UpdatedEntityEvents<'a, PerpTradeV3>>,
    pub events: bumpalo::collections::Vec<'a, ReplayableDomainEventV7<&'a common_entity::Bump>>,
}

impl<'a> common_entity::ReplayableEntityChanged for SettleHyperliquidPerpTradeChanges<'a> {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEventV7<&common_entity::Bump>> {
        self.events.iter().collect()
    }
}

impl common_entity::UseCaseV4Kernel for SettleHyperliquidPerpTradeUseCase {
    type Command = SettleHyperliquidPerpTradeCmd;
    type StateGiven = SettleHyperliquidPerpTradeState;
    type Error = SettleHyperliquidPerpTradeError;
    type StateChanged<'a> = SettleHyperliquidPerpTradeChanges<'a>;

    fn check_command_unchecked(&self, cmd: &LogEntry<Self::Command>) -> Result<(), Self::Error> {
        if cmd.settlement_batch_id == 0 {
            return Err(SettleHyperliquidPerpTradeError::InvalidSettlementBatchId);
        }
        if cmd.trade_ids.is_empty() {
            return Err(SettleHyperliquidPerpTradeError::EmptyTradeIds);
        }
        Ok(())
    }

    fn validate_state_given_unchecked(
        &self,
        cmd: &LogEntry<Self::Command>,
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
        Ok(())
    }

    fn compute_state_changed_unchecked<'a>(
        &self,
        arena: &'a common_entity::Bump,
        cmd: &LogEntry<Self::Command>,
        state: &Self::StateGiven,
    ) -> Result<Self::StateChanged<'a>, Self::Error> {
        derive_changes(arena, cmd, state)
    }
}

fn derive_changes<'a>(
    arena: &'a common_entity::Bump,
    cmd: &LogEntry<SettleHyperliquidPerpTradeCmd>,
    state: &SettleHyperliquidPerpTradeState,
) -> Result<SettleHyperliquidPerpTradeChanges<'a>, SettleHyperliquidPerpTradeError> {
    let mut changed_positions =
        bumpalo::collections::Vec::with_capacity_in(state.trades.len() * 2, arena);

    let mut changed_trades = bumpalo::collections::Vec::with_capacity_in(state.trades.len(), arena);

    let mut changed_margin_balances =
        bumpalo::collections::Vec::with_capacity_in(state.margin_balances.len(), arena);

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
            let (after, event) = before
                .transition(command, arena)
                .map_err(map_position_error)?;
            let closed_pnl = after.realized_pnl() - pnl_before;
            closed_pnls[index] = closed_pnl;
            positions.insert(key, after.clone());
            let event = if before.version() == 0 && before.is_flat() {
                after.create_event(arena, cmd.metadata())?
            } else {
                event
            };
            changed_positions.push(UpdatedEntityEvents::new(after, [event]));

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
        let (after, event) = before.transition(command, arena).map_err(map_trade_error)?;

        changed_trades.push(UpdatedEntityEvents::new(after, [event]));
    }

    changed_margin_balances.reserve(balance_deltas.len());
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
        let (after, event) =
            transition_balance(arena, cmd, &before, event).map_err(map_balance_error)?;

        changed_margin_balances.push(UpdatedEntityEvents::new(after, [event]));
    }

    let mut events = bumpalo::collections::Vec::with_capacity_in(
        changed_positions.len() + changed_margin_balances.len() + changed_trades.len(),
        arena,
    );
    for change in changed_positions.iter() {
        events.extend(change.events().iter().cloned());
    }
    for change in changed_margin_balances.iter() {
        events.extend(change.events().iter().cloned());
    }
    for change in changed_trades.iter() {
        events.extend(change.events().iter().cloned());
    }
    Ok(SettleHyperliquidPerpTradeChanges {
        changed_positions,
        changed_trades,
        changed_margin_balances,
        events,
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
