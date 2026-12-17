use common_entity::{AggregateRole, Entity, FourColorArchetype};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::PartyId;

const SCHEDULED_CANCEL_ENTITY_TYPE: u8 = 19;
const UTC_DAY_MS: u64 = 86_400_000;
const MAX_DAILY_TRIGGERS: u8 = 10;

/// 账户级“死人开关”设置；到期执行撤单由独立用例消费。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, common_entity::Entity)]
#[v7(crate_path = common_entity)]
pub struct ScheduledCancel {
    #[v7(id = 1, codec = "str")]
    party_id: PartyId,
    #[v7(id = 2, codec = "u64", optional)]
    cancel_at_ms: Option<u64>,
    #[v7(id = 3, codec = "u64", optional)]
    trigger_day_utc: Option<u64>,
    #[v7(id = 4, codec = "enum_u32")]
    trigger_count: u8,
    #[v7(id = 5, codec = "u64")]
    version: u64,
    #[v7(id = 6, codec = "u64")]
    updated_at_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ScheduledCancelError {
    #[error("scheduled cancel version overflow")]
    VersionOverflow,
    #[error("scheduled cancel is not armed")]
    NotArmed,
    #[error("scheduled cancel deadline has not arrived")]
    NotDue,
    #[error("daily scheduled cancel trigger limit reached")]
    DailyTriggerLimitReached,
    #[error("scheduled cancel trigger count overflow")]
    TriggerCountOverflow,
}

impl ScheduledCancel {
    pub fn new(party_id: PartyId) -> Self {
        Self {
            party_id,
            cancel_at_ms: None,
            trigger_day_utc: None,
            trigger_count: 0,
            version: 0,
            updated_at_ms: 0,
        }
    }

    pub fn party_id(&self) -> &PartyId {
        &self.party_id
    }

    pub const fn cancel_at_ms(&self) -> Option<u64> {
        self.cancel_at_ms
    }

    pub const fn version(&self) -> u64 {
        self.version
    }

    pub const fn trigger_day_utc(&self) -> Option<u64> {
        self.trigger_day_utc
    }

    pub const fn trigger_count(&self) -> u8 {
        self.trigger_count
    }

    pub fn trigger_count_at(&self, now_ms: u64) -> u8 {
        if self.trigger_day_utc == Some(now_ms / UTC_DAY_MS) {
            self.trigger_count
        } else {
            0
        }
    }

    pub const fn updated_at_ms(&self) -> u64 {
        self.updated_at_ms
    }

    pub fn replace(
        &mut self,
        cancel_at_ms: Option<u64>,
        updated_at_ms: u64,
    ) -> Result<Option<u64>, ScheduledCancelError> {
        let previous = self.cancel_at_ms;
        let version = self
            .version
            .checked_add(1)
            .ok_or(ScheduledCancelError::VersionOverflow)?;
        self.cancel_at_ms = cancel_at_ms;
        self.version = version;
        self.updated_at_ms = updated_at_ms;
        Ok(previous)
    }

    /// 到期触发一次死人开关，并按 UTC 自然日维护触发次数。
    pub fn trigger(&mut self, now_ms: u64) -> Result<u8, ScheduledCancelError> {
        let deadline = self.cancel_at_ms.ok_or(ScheduledCancelError::NotArmed)?;
        if now_ms < deadline {
            return Err(ScheduledCancelError::NotDue);
        }
        let day = now_ms / UTC_DAY_MS;
        let count = if self.trigger_day_utc == Some(day) {
            self.trigger_count
        } else {
            0
        };
        if count >= MAX_DAILY_TRIGGERS {
            return Err(ScheduledCancelError::DailyTriggerLimitReached);
        }
        let next_count = count
            .checked_add(1)
            .ok_or(ScheduledCancelError::TriggerCountOverflow)?;
        let version = self
            .version
            .checked_add(1)
            .ok_or(ScheduledCancelError::VersionOverflow)?;
        self.cancel_at_ms = None;
        self.trigger_day_utc = Some(day);
        self.trigger_count = next_count;
        self.version = version;
        self.updated_at_ms = now_ms;
        Ok(next_count)
    }
}

impl ScheduledCancel {
    pub const FIELD_COUNT: u16 = 6;

    pub fn create_event<'a>(
        &self,
        arena: &'a common_entity::Bump,
        metadata: &common_entity::LogEntryMetadata,
    ) -> Result<
        common_entity::ReplayableDomainEventV7<&'a common_entity::Bump>,
        common_entity::EntityError,
    > {
        let mut event = common_entity::ReplayableDomainEventV7::slot(arena, Self::FIELD_COUNT);
        event.reset_header(self, metadata, common_entity::EntityChangeTypeV7::Created);
        self.write_fields(None, &mut event)?;
        Ok(event)
    }
    pub fn write_update(
        &self,
        before: &Self,
        metadata: &common_entity::LogEntryMetadata,
        event: &mut common_entity::ReplayableDomainEventV7<&common_entity::Bump>,
    ) -> Result<(), common_entity::EntityError> {
        if common_entity::Entity::entity_id(self) != common_entity::Entity::entity_id(before) {
            return Err(common_entity::EntityError::Static("entity ID mismatch"));
        }
        event.reset_header(before, metadata, common_entity::EntityChangeTypeV7::Updated);
        self.write_fields(Some(before), event)?;
        if event.field_change_count() == 0 {
            return Err(common_entity::EntityError::NoChangesDetected);
        }
        Ok(())
    }
    pub fn update_event<'a>(
        &self,
        arena: &'a common_entity::Bump,
        before: &Self,
        metadata: &common_entity::LogEntryMetadata,
    ) -> Result<
        common_entity::ReplayableDomainEventV7<&'a common_entity::Bump>,
        common_entity::EntityError,
    > {
        let mut event = common_entity::ReplayableDomainEventV7::slot(arena, Self::FIELD_COUNT);
        self.write_update(before, metadata, &mut event)?;
        Ok(event)
    }
}

impl ScheduledCancel {
    pub fn partition(&self) -> u8 {
        (common_entity::stable_string_entity_id(self.party_id.as_ref()) % 256) as u8
    }
}

impl Entity for ScheduledCancel {
    fn entity_id(&self) -> u64 {
        common_entity::stable_string_entity_id(self.party_id.as_ref())
    }

    fn owner_id(&self) -> common_entity::PartyId {
        self.party_id
    }

    fn op_id(&self) -> common_entity::PartyId {
        self.owner_id()
    }

    fn is_derived() -> bool {
        false
    }

    fn entity_type() -> u8 {
        SCHEDULED_CANCEL_ENTITY_TYPE
    }

    fn four_color_archetype() -> FourColorArchetype {
        FourColorArchetype::MomentInterval
    }

    fn aggregate_role() -> AggregateRole {
        AggregateRole::AggregateRoot
    }

    fn lsn(&self) -> u64 {
        self.version
    }

    fn created_at(&self) -> u64 {
        todo!()
    }

    fn updated_at(&self) -> u64 {
        todo!()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trigger_clears_deadline_and_increments_same_utc_day_count() {
        let day_start = 20 * UTC_DAY_MS;
        let mut schedule = ScheduledCancel::new(PartyId::new("7").expect("valid static party id"));
        schedule
            .replace(Some(day_start + 5_000), day_start)
            .expect("arming should succeed");

        assert_eq!(schedule.trigger(day_start + 5_000), Ok(1));
        assert_eq!(schedule.cancel_at_ms(), None);
        assert_eq!(schedule.trigger_day_utc(), Some(20));
        assert_eq!(schedule.trigger_count(), 1);
    }
}
