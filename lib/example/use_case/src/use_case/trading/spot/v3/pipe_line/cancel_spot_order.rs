use common_entity::{
    EntityError, LogEntry, LogEntrySequencer, ReplayableDomainEvent, ReplayableEntityChanged,
    UpdatedEntityEvents, UseCaseV3,
};
use example_core_entity::common::identifiers::OrderId;
use example_core_entity::{
    BalanceV2, BalanceV2Command, BalanceV2Error, OrderSide, SpotOrderStatus, SpotOrderV7,
    SpotOrderV7Command,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CancelSpotOrderFsmV3Cmd {
    pub order_id: OrderId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CancelSpotOrderFsmV3State {
    pub order: SpotOrderV7,
    pub balance: BalanceV2,
}

/// 取消后的聚合状态与 FSM 原生 replay 事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CancelSpotOrderFsmV3Changes {
    pub order: UpdatedEntityEvents<SpotOrderV7>,
    pub balance: Option<UpdatedEntityEvents<BalanceV2>>,
}

impl ReplayableEntityChanged for CancelSpotOrderFsmV3Changes {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEvent> {
        let mut events = self.order.replayable_events();
        if let Some(balance) = &self.balance {
            events.extend(balance.replayable_events());
        }
        events
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CancelSpotOrderFsmV3Error {
    #[error("order oid must be greater than zero")]
    InvalidOid,
    #[error("order cloid must not be empty")]
    EmptyCloid,
    #[error("order lookup does not match the loaded order")]
    OrderLookupMismatch,
    #[error("loaded order owner does not match the command user")]
    OwnerMismatch,
    #[error("loaded order has no client order id")]
    OrderCloidMissing,
    #[error("order is not cancelable")]
    OrderNotCancelable,
    #[error("command LSN must be newer than the loaded order")]
    StaleOrder,
    #[error("balance party does not match the order owner")]
    PartyMismatch,
    #[error("balance coin does not match the asset held by the order")]
    CoinMismatch,
    #[error("cancel replay event buffer is unavailable")]
    ReplayEventBufferUnavailable,
    #[error(transparent)]
    Entity(#[from] EntityError),
}

#[derive(Debug, Clone, Copy, Default)]
pub struct CancelSpotOrderFsmV3UseCase;

impl UseCaseV3 for CancelSpotOrderFsmV3UseCase {
    type Command = CancelSpotOrderFsmV3Cmd;
    type StateGiven = CancelSpotOrderFsmV3State;
    type Error = CancelSpotOrderFsmV3Error;
    type StateChanged = CancelSpotOrderFsmV3Changes;

    fn check_command(&self, cmd: &LogEntry<Self::Command>) -> Result<(), Self::Error> {
        match &cmd.payload().order_id {
            OrderId::Oid(0) => Err(CancelSpotOrderFsmV3Error::InvalidOid),
            OrderId::Cloid(cloid) if cloid.trim().is_empty() => {
                Err(CancelSpotOrderFsmV3Error::EmptyCloid)
            }
            OrderId::Oid(_) | OrderId::Cloid(_) => Ok(()),
        }
    }

    fn validate_state_given(
        &self,
        cmd: &LogEntry<Self::Command>,
        state: &Self::StateGiven,
    ) -> Result<(), Self::Error> {
        validate_state(cmd, state)
    }

    fn compute_state_changed_only_into(
        &self,
        cmd: &LogEntry<Self::Command>,
        state: &Self::StateGiven,
        state_changed: &mut Self::StateChanged,
    ) -> Result<(), Self::Error> {
        compute_changes_into(
            &state.order,
            &state.balance,
            cmd.lsn(),
            cmd.logical_ts(),
            cmd.topic(),
            cmd.partition(),
            state_changed,
        )
    }
}

fn validate_state(
    cmd: &LogEntry<CancelSpotOrderFsmV3Cmd>,
    state: &CancelSpotOrderFsmV3State,
) -> Result<(), CancelSpotOrderFsmV3Error> {
    let order = state.order.order_base();
    if order.owner.as_ref() != cmd.party_id() {
        return Err(CancelSpotOrderFsmV3Error::OwnerMismatch);
    }
    match &cmd.payload().order_id {
        OrderId::Oid(oid) if *oid != order.order_id => {
            return Err(CancelSpotOrderFsmV3Error::OrderLookupMismatch);
        }
        OrderId::Cloid(cloid) => match order.cloid.as_deref() {
            None => return Err(CancelSpotOrderFsmV3Error::OrderCloidMissing),
            Some(loaded) if loaded != cloid => {
                return Err(CancelSpotOrderFsmV3Error::OrderLookupMismatch);
            }
            Some(_) => {}
        },
        OrderId::Oid(_) => {}
    }
    if !matches!(
        state.order.status(),
        SpotOrderStatus::Pending | SpotOrderStatus::Open | SpotOrderStatus::PartiallyFilled
    ) {
        return Err(CancelSpotOrderFsmV3Error::OrderNotCancelable);
    }
    if cmd.lsn() <= order.lsn {
        return Err(CancelSpotOrderFsmV3Error::StaleOrder);
    }
    if state.balance.party_id() != &order.owner {
        return Err(CancelSpotOrderFsmV3Error::PartyMismatch);
    }
    let held_coin = match order.side {
        OrderSide::Buy => order.symbol.quote,
        OrderSide::Sell => order.symbol.base,
    };
    if state.balance.coin_idx() != u64::from(held_coin.index()) {
        return Err(CancelSpotOrderFsmV3Error::CoinMismatch);
    }
    Ok(())
}

/// 使用调用方准备的一次性目标缓冲原地取消现货订单。
#[allow(clippy::too_many_arguments)]
fn compute_changes_into(
    order: &SpotOrderV7,
    balance: &BalanceV2,
    lsn: u64,
    logical_ts: u64,
    topic: u8,
    partition: u8,
    changes: &mut CancelSpotOrderFsmV3Changes,
) -> Result<(), CancelSpotOrderFsmV3Error> {
    let order_replay_event = changes
        .order
        .take_transition_event_buffer()
        .ok_or(CancelSpotOrderFsmV3Error::ReplayEventBufferUnavailable)?;
    let mut balance_changes = changes
        .balance
        .take()
        .ok_or(CancelSpotOrderFsmV3Error::ReplayEventBufferUnavailable)?;
    let balance_replay_event = balance_changes
        .take_transition_event_buffer()
        .ok_or(CancelSpotOrderFsmV3Error::ReplayEventBufferUnavailable)?;

    let order_command = LogEntrySequencer::from_metadata_with_topic_at(
        topic,
        partition,
        lsn,
        0,
        logical_ts,
        0,
        String::new(),
        SpotOrderV7Command::Cancel,
    );
    changes
        .order
        .transition_from(order, order_command, order_replay_event)
        .map_err(CancelSpotOrderFsmV3Error::from)?;
    let release_requirement = changes
        .order
        .after()
        .terminal_unfreeze_delta(order)
        .map_err(|error| {
            CancelSpotOrderFsmV3Error::Entity(EntityError::Custom(error.to_string()))
        })?;

    let release_amount = release_requirement.amount();
    if release_amount != Decimal::ZERO {
        if balance.coin_idx() != u64::from(release_requirement.currency().index()) {
            return Err(CancelSpotOrderFsmV3Error::Entity(EntityError::Custom(
                "balance coin does not match the asset released by the order".to_owned(),
            )));
        }
        let balance_command = LogEntrySequencer::from_metadata_with_topic_at(
            topic,
            partition,
            lsn,
            1,
            logical_ts,
            0,
            String::new(),
            BalanceV2Command::UnfreezeAndPay {
                unfreeze_amount: release_amount,
                payment_amount: Decimal::ZERO,
            },
        );
        balance_changes
            .transition_from(balance, balance_command, balance_replay_event)
            .map_err(map_balance_error)?;
        changes.balance = Some(balance_changes);
    }
    Ok(())
}

fn map_balance_error(error: BalanceV2Error) -> CancelSpotOrderFsmV3Error {
    match error {
        BalanceV2Error::Replay(error) => CancelSpotOrderFsmV3Error::Entity(error),
        error => CancelSpotOrderFsmV3Error::Entity(EntityError::Custom(format!(
            "failed to release frozen balance: {error}"
        ))),
    }
}
