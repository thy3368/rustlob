use common_entity::{
    CreatedEntityEvent, Entity, EntityError, EntityEventV7, LogEntry, ReplayableDomainEventV7,
    ReplayableEntityChanged,
};
use example_core_entity::{PlaceSpotOrderPipelineV2Cmd, SpotOrderV7, SpotOrderV7Command};

/// 现货下单步骤的成功结果，内部 create event 是唯一业务真相。
#[derive(serde::Serialize, Debug, Clone, PartialEq, Eq)]
pub struct PlaceSpotOrderPipeChanges<'a> {
    pub order: CreatedEntityEvent<'a, SpotOrderV7>,
}

impl<'a> PlaceSpotOrderPipeChanges<'a> {
    pub fn after(&self) -> &SpotOrderV7 {
        self.order.after()
    }
}

impl<'a> ReplayableEntityChanged for PlaceSpotOrderPipeChanges<'a> {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEventV7<&common_entity::Bump>> {
        self.order.replayable_events()
    }
}

/// 在显式事件位置创建一个 `Pending` 现货订单。
pub fn place_spot_order<'a>(
    arena: &'a common_entity::Bump,
    command: LogEntry<PlaceSpotOrderPipelineV2Cmd>,
) -> Result<PlaceSpotOrderPipeChanges<'a>, EntityError> {
    let metadata = command.metadata().clone();
    let mut order = SpotOrderV7::create(SpotOrderV7Command::Create(command))?;
    let mut event = order.create_event(arena, &metadata)?;
    event.domain_event_type = 1;

    let order = CreatedEntityEvent::new(order, [event]);
    Ok(PlaceSpotOrderPipeChanges { order })
}
