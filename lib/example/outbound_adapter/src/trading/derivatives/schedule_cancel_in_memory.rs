use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use common_entity::{
    Entity, LogEntry, ReplayableDomainEvent, ReplayableEntityChanges, StateSinkV3, StateSourceV3,
};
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
    persisted_events: Vec<ReplayableDomainEvent>,
    published_events: Vec<ReplayableDomainEvent>,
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

impl StateSourceV3<ScheduleHyperliquidCancelUseCase> for HyperliquidScheduleCancelInMemoryOutbound {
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

impl StateSourceV3<TriggerScheduledCancelUseCase> for HyperliquidScheduleCancelInMemoryOutbound {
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

impl StateSinkV3<ScheduleHyperliquidCancelUseCase> for HyperliquidScheduleCancelInMemoryOutbound {
    type Error = HyperliquidScheduleCancelOutboundError;

    fn replay(&mut self, changed: &ScheduleHyperliquidCancelChanges) -> Result<(), Self::Error> {
        let events = changed.replayable_events();
        let mut state = self.lock()?;
        let mut next = state.clone();
        let after = &changed.changed_schedule.after;
        next.schedules
            .insert(after.party_id().clone(), after.clone());
        next.persisted_events
            .extend(events.iter().map(|event| (*event).clone()));
        next.published_events.extend(events.into_iter().cloned());
        *state = next;
        Ok(())
    }
}

impl StateSinkV3<TriggerScheduledCancelUseCase> for HyperliquidScheduleCancelInMemoryOutbound {
    type Error = HyperliquidScheduleCancelOutboundError;

    fn replay(&mut self, changed: &TriggerScheduledCancelChanges) -> Result<(), Self::Error> {
        let events = changed.replayable_events();
        let mut state = self.lock()?;
        let mut next = state.clone();
        let schedule = &changed.changed_schedule.after;
        next.schedules
            .insert(schedule.party_id().clone(), schedule.clone());
        for pair in &changed.canceled_spot_orders {
            next.spot_orders
                .insert(pair.after.entity_id(), pair.after.clone());
        }
        for pair in &changed.changed_spot_balances {
            next.balances
                .insert(pair.after.entity_id(), pair.after.clone());
        }
        for pair in &changed.canceled_perp_orders {
            next.perp_orders
                .insert(pair.after.entity_id(), pair.after.clone());
        }
        next.persisted_events
            .extend(events.iter().map(|event| (*event).clone()));
        next.published_events.extend(events.into_iter().cloned());
        *state = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use common_entity::fsm_v2::Fsm as FsmV2;
    use common_entity::{LogEntrySequencer, Shard, UseCaseExecutorV3};
    use example_core_use_case::account::coin::Coin;
    use example_core_use_case::account::symbol::Symbol;
    use example_core_use_case::common::common_order::OrderBase;
    use example_core_use_case::{OrderSide, ScheduleHyperliquidCancelCmd, SpotOrderV7Command};
    use rust_decimal::Decimal;

    use super::*;

    fn user() -> PartyId {
        PartyId::from("7")
    }
    const NOW_MS: u64 = 1_700_000_000_000;
    const DUE_MS: u64 = NOW_MS + 5_000;

    fn order_base(order_id: u64, side: OrderSide) -> OrderBase {
        OrderBase {
            owner: user(),
            order_id,
            symbol: Symbol::new(3, Coin::BTC, Coin::USDC),
            side,
            limit_px: Decimal::from(100),
            size: Decimal::from(2),
            orig_size: Decimal::from(2),
            status: SpotOrderStatus::Open,
            created_at: NOW_MS,
            updated_at: NOW_MS,
            ..OrderBase::default()
        }
    }

    #[test]
    fn setting_and_triggering_share_one_authoritative_store() {
        let mut outbound = HyperliquidScheduleCancelInMemoryOutbound::default();
        let spot = SpotOrderV7::from_record(order_base(11, OrderSide::Buy))
            .expect("spot fixture should be valid");
        let release = {
            let command = LogEntrySequencer::from_metadata_with_topic(
                spot.topic(),
                spot.partition(),
                9,
                DUE_MS,
                0,
                0,
                spot.party_id(),
                SpotOrderV7Command::Cancel,
            );
            let canceled = FsmV2::transition(&spot, command).expect("fixture should cancel");
            canceled
                .terminal_unfreeze_delta(&spot)
                .expect("fixture should release")
        };
        outbound
            .seed_spot_order(spot)
            .expect("spot seed should succeed");
        outbound
            .seed_balance(BalanceV2::new(
                user(),
                70,
                u64::from(release.currency().index()),
                Decimal::ZERO,
                release.amount(),
                0,
                NOW_MS,
            ))
            .expect("balance seed should succeed");
        outbound
            .seed_perp_order(PerpOrderV3 {
                replay_events: Vec::new(),
                comon_order: order_base(12, OrderSide::Sell),
                reduce_only: false,
                is_liquidation: false,
            })
            .expect("perp seed should succeed");

        let schedule = LogEntrySequencer::from_metadata(
            1,
            NOW_MS,
            1,
            1,
            common_entity::SYSTEM_USER_ID.to_owned(),
            ScheduleHyperliquidCancelCmd {
                party_id: user(),
                cancel_at_ms: Some(DUE_MS),
                now_ms: NOW_MS,
            },
        );
        UseCaseExecutorV3
            .execute::<ScheduleHyperliquidCancelUseCase, _>(
                &ScheduleHyperliquidCancelUseCase,
                &schedule,
                &mut outbound,
            )
            .expect("schedule should persist and replay");
        assert_eq!(
            outbound
                .due_user_ids(DUE_MS - 1, 10)
                .expect("scan should work"),
            vec![]
        );
        assert_eq!(
            outbound.due_user_ids(DUE_MS, 10).expect("scan should work"),
            vec![user()]
        );

        let trigger = LogEntrySequencer::from_metadata(
            2,
            DUE_MS,
            0,
            1,
            common_entity::SYSTEM_USER_ID.to_owned(),
            TriggerScheduledCancelCmd {
                party_id: user(),
                now_ms: DUE_MS,
            },
        );
        UseCaseExecutorV3
            .execute::<TriggerScheduledCancelUseCase, _>(
                &TriggerScheduledCancelUseCase,
                &trigger,
                &mut outbound,
            )
            .expect("due schedule should atomically cancel all orders");

        let snapshot = outbound.snapshot().expect("snapshot should work");
        assert_eq!(snapshot.schedules[0].cancel_at_ms(), None);
        assert_eq!(snapshot.schedules[0].trigger_count(), 1);
        assert_eq!(snapshot.spot_orders[0].status(), SpotOrderStatus::Canceled);
        assert_eq!(
            snapshot.perp_orders[0].comon_order.status,
            SpotOrderStatus::Canceled
        );
        assert_eq!(snapshot.balances[0].frozen(), Decimal::ZERO);
        assert_eq!(snapshot.persisted_event_count, 5);
        assert_eq!(snapshot.published_event_count, 5);
    }
}
