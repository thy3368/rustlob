use std::collections::HashSet;

use common_entity::{
    EntityError, LogEntry, LogEntrySequencer, ReplayableDomainEvent, TrackDiff, UpdatedEntityEvents,
};
use example_core_entity::spot::{SpotOrderV7, SpotOrderV7Command};
use example_core_entity::{
    BalanceV2, BalanceV2Command, BalanceV2Error, PartyId, PerpOrderV3, PerpOrderV3Error,
    PerpOrderV3Event, ScheduledCancel, ScheduledCancelError, SpotAmountConversionError,
};
use rust_decimal::Decimal;
use thiserror::Error;

use crate::support::transition_balance;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggerScheduledCancelCmd {
    pub party_id: PartyId,
    pub now_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggerScheduledCancelState {
    pub scheduled_cancel: ScheduledCancel,
    pub spot_orders: Vec<SpotOrderV7>,
    pub spot_balances: Vec<BalanceV2>,
    pub perp_orders: Vec<PerpOrderV3>,
}

/// 供 on-time adapter 查询已到期计划的 outbound port。
pub trait DueScheduledCancelSource {
    type Error;

    fn due_user_ids(&self, now_ms: u64, limit: usize) -> Result<Vec<PartyId>, Self::Error>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggerScheduledCancelChanges {
    pub changed_schedule: UpdatedEntityEvents<ScheduledCancel>,
    pub canceled_spot_orders: Vec<UpdatedEntityEvents<SpotOrderV7>>,
    pub changed_spot_balances: Vec<UpdatedEntityEvents<BalanceV2>>,
    pub canceled_perp_orders: Vec<UpdatedEntityEvents<PerpOrderV3>>,
    pub trigger_count_today: u8,
    events: Vec<ReplayableDomainEvent>,
}

impl TriggerScheduledCancelChanges {
    /// 在计算窗口外准备可复用的结果容器。
    pub fn preallocated(state: &TriggerScheduledCancelState) -> Self {
        let mut schedule_event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
        schedule_event
            .field_changes
            .reserve(ScheduledCancel::MAX_FIELD_CHANGES);
        Self {
            changed_schedule: UpdatedEntityEvents::from_event_slots(
                state.scheduled_cancel.clone(),
                vec![schedule_event],
            ),
            canceled_spot_orders: Vec::with_capacity(state.spot_orders.len()),
            changed_spot_balances: Vec::with_capacity(state.spot_balances.len()),
            canceled_perp_orders: Vec::with_capacity(state.perp_orders.len()),
            trigger_count_today: 0,
            events: Vec::with_capacity(
                1 + state.spot_orders.len() + state.spot_balances.len() + state.perp_orders.len(),
            ),
        }
    }
}

impl common_entity::ReplayableEntityChanged for TriggerScheduledCancelChanges {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEvent> {
        self.events.iter().collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TriggerScheduledCancelError {
    #[error("scheduled cancel state belongs to a different user")]
    UserMismatch,
    #[error("loaded order belongs to a different user")]
    OrderOwnerMismatch,
    #[error("loaded order ids must be unique")]
    DuplicateOrderId,
    #[error("too many subcommands for one log entry")]
    CommandIndexOverflow,
    #[error("command LSN must be newer than every loaded spot order")]
    StaleSpotOrder,
    #[error("spot release balance is missing")]
    MissingSpotBalance,
    #[error("multiple spot balances match one release asset")]
    AmbiguousSpotBalance,
    #[error(transparent)]
    Schedule(#[from] ScheduledCancelError),
    #[error(transparent)]
    SpotOrder(#[from] EntityError),
    #[error(transparent)]
    SpotAmount(#[from] SpotAmountConversionError),
    #[error(transparent)]
    BalanceV2(#[from] BalanceV2Error),
    #[error(transparent)]
    PerpOrder(#[from] PerpOrderV3Error),
}

#[derive(Debug, Clone, Copy, Default)]
pub struct TriggerScheduledCancelUseCase;

impl common_entity::UseCaseV3Kernel for TriggerScheduledCancelUseCase {
    type Command = TriggerScheduledCancelCmd;
    type StateGiven = TriggerScheduledCancelState;
    type Error = TriggerScheduledCancelError;
    type StateChanged = TriggerScheduledCancelChanges;

    fn validate_state_given_unchecked(
        &self,
        cmd: &LogEntry<Self::Command>,
        state: &Self::StateGiven,
    ) -> Result<(), Self::Error> {
        if state.scheduled_cancel.party_id() != &cmd.party_id {
            return Err(TriggerScheduledCancelError::UserMismatch);
        }
        let mut ids = HashSet::with_capacity(state.spot_orders.len() + state.perp_orders.len());
        for order in &state.spot_orders {
            if order.order_base().owner != cmd.party_id {
                return Err(TriggerScheduledCancelError::OrderOwnerMismatch);
            }
            if !ids.insert(order.order_base().order_id) {
                return Err(TriggerScheduledCancelError::DuplicateOrderId);
            }
            if cmd.lsn() <= order.order_base().lsn {
                return Err(TriggerScheduledCancelError::StaleSpotOrder);
            }
        }
        for order in &state.perp_orders {
            if order.comon_order.owner != cmd.party_id {
                return Err(TriggerScheduledCancelError::OrderOwnerMismatch);
            }
            if !ids.insert(order.comon_order.order_id) {
                return Err(TriggerScheduledCancelError::DuplicateOrderId);
            }
        }
        Ok(())
    }

    fn compute_state_changed_only_into_unchecked(
        &self,
        cmd: &LogEntry<Self::Command>,
        state: &Self::StateGiven,
        state_changed: &mut Self::StateChanged,
    ) -> Result<(), Self::Error> {
        let changed = (|| -> Result<Self::StateChanged, Self::Error> {
            let schedule_before = state.scheduled_cancel.clone();
            let mut schedule_after = schedule_before.clone();
            let trigger_count_today = schedule_after.trigger(cmd.now_ms)?;

            let mut balances_after = state.spot_balances.clone();
            let mut canceled_spot_orders = Vec::with_capacity(state.spot_orders.len());
            for before in &state.spot_orders {
                let command = LogEntrySequencer::from_metadata_with_topic(
                    0,
                    before.partition(),
                    cmd.lsn(),
                    cmd.logical_ts(),
                    cmd.request_id(),
                    common_entity::PartyId::default(),
                    SpotOrderV7Command::Cancel,
                );
                let after = crate::support::transition_fsm(before, command)?;
                let release = after.terminal_unfreeze_delta(before)?;
                let coin_idx = u64::from(release.currency().index());
                let mut matching = balances_after.iter_mut().filter(|balance| {
                    balance.party_id() == &cmd.party_id && balance.coin_idx() == coin_idx
                });
                let balance = matching
                    .next()
                    .ok_or(TriggerScheduledCancelError::MissingSpotBalance)?;
                if matching.next().is_some() {
                    return Err(TriggerScheduledCancelError::AmbiguousSpotBalance);
                }
                *balance = transition_balance(
                    &*balance,
                    cmd.lsn(),
                    cmd.logical_ts(),
                    BalanceV2Command::UnfreezeAndPay {
                        unfreeze_amount: release.amount(),
                        payment_amount: Decimal::ZERO,
                    },
                )?;
                let event = after.track_update_event_from(before, cmd.metadata())?;
                canceled_spot_orders.push(UpdatedEntityEvents::new(after, vec![event]));
            }

            let changed_spot_balances: Vec<UpdatedEntityEvents<BalanceV2>> = state
                .spot_balances
                .iter()
                .cloned()
                .zip(balances_after)
                .filter(|(before, after)| before != after)
                .map(|(before, after)| {
                    let event = after.track_update_event_from(&before, cmd.metadata())?;
                    Ok(UpdatedEntityEvents::new(after, vec![event]))
                })
                .collect::<Result<_, EntityError>>()?;

            let mut canceled_perp_orders = Vec::with_capacity(state.perp_orders.len());
            for before in &state.perp_orders {
                let command_index = u32::try_from(
                    canceled_spot_orders.len()
                        + changed_spot_balances.len()
                        + canceled_perp_orders.len(),
                )
                .map_err(|_| TriggerScheduledCancelError::CommandIndexOverflow)?;
                let command = LogEntrySequencer::derive_at(
                    cmd,
                    command_index,
                    PerpOrderV3Event::Cancel {
                        timestamp: cmd.logical_ts(),
                        lsn: cmd.lsn(),
                    },
                );
                let after = crate::support::transition_fsm(before, command)?;
                let event = after.track_update_event_from(before, cmd.metadata())?;
                canceled_perp_orders.push(UpdatedEntityEvents::new(after, vec![event]));
            }

            let schedule_event =
                schedule_after.track_update_event_from(&schedule_before, cmd.metadata())?;
            let mut events = vec![schedule_event.clone()];
            for change in &canceled_spot_orders {
                events.extend(change.events().iter().cloned());
            }
            for change in &changed_spot_balances {
                events.extend(change.events().iter().cloned());
            }
            for change in &canceled_perp_orders {
                events.extend(change.events().iter().cloned());
            }
            for (index, event) in events.iter_mut().enumerate() {
                event.command_index = u32::try_from(index)
                    .map_err(|_| TriggerScheduledCancelError::CommandIndexOverflow)?;
            }
            let changed_schedule =
                UpdatedEntityEvents::new(schedule_after, vec![events[0].clone()]);
            let changed = TriggerScheduledCancelChanges {
                changed_schedule,
                canceled_spot_orders,
                changed_spot_balances,
                canceled_perp_orders,
                trigger_count_today,
                events,
            };
            Ok(changed)
        })()?;
        *state_changed = changed;
        Ok(())
    }
}
