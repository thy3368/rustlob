use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use common_entity::{Entity, LogEntry, ReplayableEntityChanged, StateSinkV4, StateSourceV4};
use example_core_use_case::{
    BalanceV2, DueScheduledCancelSource, PartyId, PerpOrderV3, ScheduleHyperliquidCancelChanges,
    ScheduleHyperliquidCancelCmd, ScheduleHyperliquidCancelState, ScheduleHyperliquidCancelUseCase,
    ScheduledCancel, SpotOrderStatus, SpotOrderV7, TriggerScheduledCancelChanges,
    TriggerScheduledCancelCmd, TriggerScheduledCancelState, TriggerScheduledCancelUseCase,
};
use thiserror::Error;

#[derive(Debug, Clone)]
struct State {
    schedules: HashMap<PartyId, ScheduledCancel>,
    spot_orders: HashMap<u64, SpotOrderV7>,
    perp_orders: HashMap<u64, PerpOrderV3>,
    balances: HashMap<u64, BalanceV2>,
    persisted_events: Vec<common_entity::AlignedVec>,
    published_events: Vec<common_entity::AlignedVec>,
}

impl State {
    fn new() -> Self {
        Self {
            schedules: HashMap::new(),
            spot_orders: HashMap::new(),
            perp_orders: HashMap::new(),
            balances: HashMap::new(),
            persisted_events: Vec::new(),
            published_events: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct HyperliquidScheduleCancelInMemoryOutbound {
    state: Arc<Mutex<State>>,
}

impl Default for HyperliquidScheduleCancelInMemoryOutbound {
    fn default() -> Self {
        Self {
            state: Arc::new(Mutex::new(State::new())),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HyperliquidScheduleCancelSnapshot {
    pub schedules: Vec<ScheduledCancel>,
    pub spot_orders: Vec<SpotOrderV7>,
    pub perp_orders: Vec<PerpOrderV3>,
    pub balances: Vec<BalanceV2>,
    pub persisted_event_count: usize,
    pub published_event_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum HyperliquidScheduleCancelOutboundError {
    #[error("V7 event encoding failed")]
    EventEncoding,
    #[error("schedule cancel store unavailable")]
    StoreUnavailable,
    #[error("scheduled cancel state not found")]
    ScheduleNotFound,
    #[error("stale replay event for entity {entity_id}: expected version {expected}, got {actual}")]
    StaleEvent {
        entity_id: u64,
        expected: u64,
        actual: u64,
    },
    #[error("failed to decode schedule cancel replay event")]
    EventDecodeFailed,
    #[error("failed to replay schedule cancel event: {0}")]
    ReplayFailed(String),
}

impl HyperliquidScheduleCancelInMemoryOutbound {
    pub fn seed_spot_order(
        &self,
        order: SpotOrderV7,
    ) -> Result<(), HyperliquidScheduleCancelOutboundError> {
        self.lock()?
            .spot_orders
            .insert(order.order_base().order_id, order);
        Ok(())
    }

    pub fn seed_perp_order(
        &self,
        order: PerpOrderV3,
    ) -> Result<(), HyperliquidScheduleCancelOutboundError> {
        self.lock()?
            .perp_orders
            .insert(order.comon_order.order_id, order);
        Ok(())
    }

    pub fn seed_balance(
        &self,
        balance: BalanceV2,
    ) -> Result<(), HyperliquidScheduleCancelOutboundError> {
        self.lock()?.balances.insert(balance.entity_id(), balance);
        Ok(())
    }

    pub fn snapshot(
        &self,
    ) -> Result<HyperliquidScheduleCancelSnapshot, HyperliquidScheduleCancelOutboundError> {
        let state = self.lock()?;
        Ok(HyperliquidScheduleCancelSnapshot {
            schedules: state.schedules.values().cloned().collect(),
            spot_orders: state.spot_orders.values().cloned().collect(),
            perp_orders: state.perp_orders.values().cloned().collect(),
            balances: state.balances.values().cloned().collect(),
            persisted_event_count: state.persisted_events.len(),
            published_event_count: state.published_events.len(),
        })
    }

    fn lock(&self) -> Result<MutexGuard<'_, State>, HyperliquidScheduleCancelOutboundError> {
        self.state
            .lock()
            .map_err(|_| HyperliquidScheduleCancelOutboundError::StoreUnavailable)
    }
}

impl DueScheduledCancelSource for HyperliquidScheduleCancelInMemoryOutbound {
    type Error = HyperliquidScheduleCancelOutboundError;

    fn due_user_ids(&self, now_ms: u64, limit: usize) -> Result<Vec<PartyId>, Self::Error> {
        let state = self.lock()?;
        let mut due = state
            .schedules
            .values()
            .filter_map(|schedule| {
                schedule
                    .cancel_at_ms()
                    .filter(|deadline| *deadline <= now_ms)
                    .map(|deadline| (deadline, schedule.party_id().clone()))
            })
            .collect::<Vec<_>>();
        due.sort_unstable_by(|left, right| left.cmp(right));
        due.truncate(limit);
        Ok(due.into_iter().map(|(_, party_id)| party_id).collect())
    }
}

impl StateSourceV4<ScheduleHyperliquidCancelUseCase> for HyperliquidScheduleCancelInMemoryOutbound {
    type Error = HyperliquidScheduleCancelOutboundError;

    fn load_given_state(
        &self,
        cmd: &LogEntry<ScheduleHyperliquidCancelCmd>,
    ) -> Result<ScheduleHyperliquidCancelState, Self::Error> {
        let state = self.lock()?;
        Ok(ScheduleHyperliquidCancelState {
            scheduled_cancel: state
                .schedules
                .get(&cmd.party_id)
                .cloned()
                .unwrap_or_else(|| ScheduledCancel::new(cmd.party_id.clone())),
        })
    }
}

impl StateSourceV4<TriggerScheduledCancelUseCase> for HyperliquidScheduleCancelInMemoryOutbound {
    type Error = HyperliquidScheduleCancelOutboundError;

    fn load_given_state(
        &self,
        cmd: &LogEntry<TriggerScheduledCancelCmd>,
    ) -> Result<TriggerScheduledCancelState, Self::Error> {
        let state = self.lock()?;
        let scheduled_cancel = state
            .schedules
            .get(&cmd.party_id)
            .cloned()
            .ok_or(HyperliquidScheduleCancelOutboundError::ScheduleNotFound)?;
        Ok(TriggerScheduledCancelState {
            scheduled_cancel,
            spot_orders: state
                .spot_orders
                .values()
                .filter(|order| {
                    order.order_base().owner == cmd.party_id && !is_terminal(order.status())
                })
                .cloned()
                .collect(),
            spot_balances: state
                .balances
                .values()
                .filter(|balance| balance.party_id() == &cmd.party_id)
                .cloned()
                .collect(),
            perp_orders: state
                .perp_orders
                .values()
                .filter(|order| {
                    order.comon_order.owner == cmd.party_id
                        && !is_terminal(order.comon_order.status)
                })
                .cloned()
                .collect(),
        })
    }
}

fn is_terminal(status: SpotOrderStatus) -> bool {
    matches!(
        status,
        SpotOrderStatus::Filled | SpotOrderStatus::Canceled | SpotOrderStatus::Rejected
    )
}

impl StateSinkV4<ScheduleHyperliquidCancelUseCase> for HyperliquidScheduleCancelInMemoryOutbound {
    type Error = HyperliquidScheduleCancelOutboundError;

    fn replay(&mut self, changed: &ScheduleHyperliquidCancelChanges) -> Result<(), Self::Error> {
        let events = changed.replayable_events();
        let mut state = self.lock()?;
        let mut next = state.clone();
        let after = changed.changed_schedule.after();
        next.schedules
            .insert(after.party_id().clone(), after.clone());
        let encoded = events
            .iter()
            .map(|e| e.encode())
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| Self::Error::EventEncoding)?;
        next.persisted_events.extend(encoded.iter().cloned());
        next.published_events.extend(encoded);
        *state = next;
        Ok(())
    }
}

impl StateSinkV4<TriggerScheduledCancelUseCase> for HyperliquidScheduleCancelInMemoryOutbound {
    type Error = HyperliquidScheduleCancelOutboundError;

    fn replay(&mut self, changed: &TriggerScheduledCancelChanges) -> Result<(), Self::Error> {
        let events = changed.replayable_events();
        let mut state = self.lock()?;
        let mut next = state.clone();
        let schedule = changed.changed_schedule.after();
        next.schedules
            .insert(schedule.party_id().clone(), schedule.clone());
        for pair in &changed.canceled_spot_orders {
            next.spot_orders
                .insert(pair.after().entity_id(), pair.after().clone());
        }
        for pair in &changed.changed_spot_balances {
            next.balances
                .insert(pair.after().entity_id(), pair.after().clone());
        }
        for pair in &changed.canceled_perp_orders {
            next.perp_orders
                .insert(pair.after().entity_id(), pair.after().clone());
        }
        let encoded = events
            .iter()
            .map(|e| e.encode())
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| Self::Error::EventEncoding)?;
        next.persisted_events.extend(encoded.iter().cloned());
        next.published_events.extend(encoded);
        *state = next;
        Ok(())
    }
}
