use common_entity::{
    EntityError, LogEntrySequencer, ReplayableDomainEvent, ReplayableEntityChanged, TrackDiff,
    UpdatedEntityEvents,
};
use example_core_entity::{
    BalanceV2, BalanceV2Command, BalanceV2Error, SpotOrderV7, SpotOrderV7Command,
};

/// 冻结现货订单步骤产生的订单与余额变化。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreezeSpotOrderPipeChanges {
    pub order: UpdatedEntityEvents<SpotOrderV7>,
    pub balance: UpdatedEntityEvents<BalanceV2>,
}

impl ReplayableEntityChanged for FreezeSpotOrderPipeChanges {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEvent> {
        let mut events = self.order.replayable_events();
        events.extend(self.balance.replayable_events());
        events
    }
}

/// 从指定 `command_index` 起连续生成订单和余额冻结事件。
pub fn freeze_spot_order_from(
    order: &SpotOrderV7,
    balance: &BalanceV2,
    lsn: u64,
    command_index: u32,
    logical_ts: u64,
    topic: u8,
    partition: u8,
) -> Result<FreezeSpotOrderPipeChanges, EntityError> {
    if balance.party_id() != &order.order_base().owner {
        return Err(EntityError::Custom(
            "balance owner does not match the order owner".to_owned(),
        ));
    }
    let order_command = LogEntrySequencer::from_metadata_with_topic_at(
        topic,
        partition,
        lsn,
        command_index,
        logical_ts,
        0,
        common_entity::PartyId::default(),
        SpotOrderV7Command::Freeze,
    );
    let mut order_after = order.clone();
    let mut order_event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
    order_event
        .field_changes
        .reserve(SpotOrderV7::MAX_FIELD_CHANGES);
    crate::support::transition_fsm_with_event(
        order,
        order_command,
        &mut order_after,
        &mut order_event,
    )?;
    let order_changes = UpdatedEntityEvents::new(order_after, vec![order_event]);
    let requirement = order_changes
        .after()
        .taker_freeze_amount()
        .map_err(|error| EntityError::Custom(format!("failed to derive freeze amount: {error}")))?;
    if balance.coin_idx() != u64::from(requirement.currency().index()) {
        return Err(EntityError::Custom(
            "balance coin does not match the asset frozen by the order".to_owned(),
        ));
    }

    let balance_command = LogEntrySequencer::from_metadata_with_topic_at(
        topic,
        partition,
        lsn,
        command_index
            .checked_add(1)
            .ok_or_else(|| EntityError::Custom("freeze command index overflow".to_owned()))?,
        logical_ts,
        0,
        *balance.party_id(),
        BalanceV2Command::Freeze {
            amount: requirement.amount(),
        },
    );
    let mut balance_after = balance.clone();
    let mut balance_event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
    balance_event
        .field_changes
        .reserve(BalanceV2::MAX_FIELD_CHANGES);
    crate::support::transition_fsm_with_event(
        balance,
        balance_command,
        &mut balance_after,
        &mut balance_event,
    )
    .map_err(map_balance_error)?;
    let balance_changes = UpdatedEntityEvents::new(balance_after, vec![balance_event]);

    Ok(FreezeSpotOrderPipeChanges {
        order: order_changes,
        balance: balance_changes,
    })
}

fn map_balance_error(error: BalanceV2Error) -> EntityError {
    match error {
        BalanceV2Error::Replay(error) => error,
        error => EntityError::Custom(format!("failed to freeze balance: {error}")),
    }
}
