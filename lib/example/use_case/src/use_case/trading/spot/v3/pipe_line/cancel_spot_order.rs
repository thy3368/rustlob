use common_entity::{
    EntityError, EntityEventV7, LogEntry, LogEntrySequencer, ReplayableDomainEventV7,
    ReplayableEntityChanged, UpdatedEntityEvents,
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
pub struct CancelSpotOrderFsmV3Changes<'a> {
    pub order: UpdatedEntityEvents<'a, SpotOrderV7>,
    pub balance: Option<UpdatedEntityEvents<'a, BalanceV2>>,
    spare_balance: Option<UpdatedEntityEvents<'a, BalanceV2>>,
}
impl<'a> CancelSpotOrderFsmV3Changes<'a> {
    pub fn order_only(order: UpdatedEntityEvents<'a, SpotOrderV7>) -> Self {
        Self {
            order,
            balance: None,
            spare_balance: None,
        }
    }
    pub fn preallocated(arena: &'a common_entity::Bump, state: &CancelSpotOrderFsmV3State) -> Self {
        Self {
            order: UpdatedEntityEvents::from_event_slots(
                state.order,
                [ReplayableDomainEventV7::slot(
                    arena,
                    SpotOrderV7::FIELD_COUNT,
                )],
            ),
            balance: None,
            spare_balance: Some(Self::balance_slot(arena, state.balance)),
        }
    }
    fn balance_slot(
        arena: &'a common_entity::Bump,
        balance: BalanceV2,
    ) -> UpdatedEntityEvents<'a, BalanceV2> {
        UpdatedEntityEvents::from_event_slots(
            balance,
            [ReplayableDomainEventV7::slot(arena, BalanceV2::FIELD_COUNT)],
        )
    }
}

impl<'a> ReplayableEntityChanged for CancelSpotOrderFsmV3Changes<'a> {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEventV7<&common_entity::Bump>> {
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

impl common_entity::UseCaseV3Kernel for CancelSpotOrderFsmV3UseCase {
    type Command = CancelSpotOrderFsmV3Cmd;
    type StateGiven = CancelSpotOrderFsmV3State;
    type Error = CancelSpotOrderFsmV3Error;
    type StateChanged<'a> = CancelSpotOrderFsmV3Changes<'a>;

    fn check_command_unchecked(&self, cmd: &LogEntry<Self::Command>) -> Result<(), Self::Error> {
        match &cmd.payload().order_id {
            OrderId::Oid(0) => Err(CancelSpotOrderFsmV3Error::InvalidOid),
            OrderId::Oid(_) | OrderId::Cloid(_) => Ok(()),
        }
    }

    fn validate_state_given_unchecked(
        &self,
        cmd: &LogEntry<Self::Command>,
        state: &Self::StateGiven,
    ) -> Result<(), Self::Error> {
        validate_state(cmd, state)
    }

    fn compute_state_changed_into_unchecked<'a>(
        &self,
        arena: &'a common_entity::Bump,
        cmd: &LogEntry<Self::Command>,
        state: &Self::StateGiven,
        out: &mut Self::StateChanged<'a>,
    ) -> Result<(), Self::Error> {
        let order = &state.order;
        let balance = &state.balance;
        let order_changes = &mut out.order;
        order_changes.reset_from(order);
        if let Some(mut slot) = out.balance.take() {
            slot.reset_from(balance);
            out.spare_balance = Some(slot);
        }
        let order_command = LogEntrySequencer::from_metadata_with_topic_at(
            cmd.topic(),
            cmd.partition(),
            cmd.lsn(),
            0,
            cmd.logical_ts(),
            0,
            common_entity::PartyId::default(),
            SpotOrderV7Command::Cancel,
        );
        order_changes
            .transition_from(order, order_command)
            .map_err(CancelSpotOrderFsmV3Error::from)?;
        let release_requirement = order_changes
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
                cmd.topic(),
                cmd.partition(),
                cmd.lsn(),
                1,
                cmd.logical_ts(),
                0,
                common_entity::PartyId::default(),
                BalanceV2Command::UnfreezeAndPay {
                    unfreeze_amount: release_amount,
                    payment_amount: Decimal::ZERO,
                },
            );
            let slot = out
                .spare_balance
                .get_or_insert_with(|| CancelSpotOrderFsmV3Changes::balance_slot(arena, *balance));
            slot.reset_from(balance);
            slot.transition_from(balance, balance_command)
                .map_err(map_balance_error)?;
            out.balance = out.spare_balance.take();
        }
        Ok(())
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
        OrderId::Cloid(cloid) => match order.cloid {
            None => return Err(CancelSpotOrderFsmV3Error::OrderCloidMissing),
            Some(loaded) if loaded != *cloid => {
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

fn map_balance_error(error: BalanceV2Error) -> CancelSpotOrderFsmV3Error {
    match error {
        BalanceV2Error::Replay(error) => CancelSpotOrderFsmV3Error::Entity(error),
        error => CancelSpotOrderFsmV3Error::Entity(EntityError::Custom(format!(
            "failed to release frozen balance: {error}"
        ))),
    }
}
