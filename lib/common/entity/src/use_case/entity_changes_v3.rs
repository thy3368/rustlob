use crate::fsm_v2::Fsm;
use crate::{EntityError, LogEntry, ReplayableDomainEvent};

/// 新建实体的 after truth 与对应 create event。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedEntityEvent<E> {
    after: E,
    event: ReplayableDomainEvent,
}

impl<E> CreatedEntityEvent<E> {
    pub fn new(after: E, event: ReplayableDomainEvent) -> Self {
        Self { after, event }
    }

    pub fn after(&self) -> &E {
        &self.after
    }

    pub fn event(&self) -> &ReplayableDomainEvent {
        &self.event
    }
}

/// 一个实体在本次 use case 中的最终 after truth 与有序迁移事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdatedEntityEvents<E> {
    after: E,
    events: Vec<ReplayableDomainEvent>,
    active_event_count: usize,
}

impl<E> UpdatedEntityEvents<E> {
    /// 从已完成的迁移结果构造 changes。
    pub fn new(after: E, events: Vec<ReplayableDomainEvent>) -> Self {
        let active_event_count = events.len();
        Self {
            after,
            events,
            active_event_count,
        }
    }

    /// 在热路径外预分配事件 slots 及每个 slot 的字段缓冲。
    pub fn preallocated(after: E, event_slots: usize, field_capacity: usize) -> Self {
        let mut events = Vec::with_capacity(event_slots);
        for _ in 0..event_slots {
            let mut event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
            event.field_changes.reserve(field_capacity);
            events.push(event);
        }
        Self {
            after,
            events,
            active_event_count: 0,
        }
    }

    pub fn after(&self) -> &E {
        &self.after
    }

    pub fn events(&self) -> &[ReplayableDomainEvent] {
        self.events.get(..self.active_event_count).unwrap_or(&[])
    }

    /// 重置本次计算的提交位置，保留所有事件 slot 及字段容量。
    pub fn reset_events(&mut self) {
        self.active_event_count = 0;
    }
}

impl<E: Fsm> UpdatedEntityEvents<E> {
    /// 使用下一个预分配 event slot 原地完成一次 FSM 迁移。
    pub fn transition_from(
        &mut self,
        before: &E,
        command: LogEntry<E::Command>,
    ) -> Result<(), E::Error> {
        let event = self
            .events
            .get_mut(self.active_event_count)
            .ok_or_else(|| {
                E::Error::from(EntityError::Custom("replay event buffer exhausted".into()))
            })?;
        before.transition_into(command, &mut self.after, event)?;
        self.active_event_count = self.active_event_count.checked_add(1).ok_or_else(|| {
            E::Error::from(EntityError::Custom(
                "active replay event count overflow".into(),
            ))
        })?;
        Ok(())
    }
}

/// `StateChanged` 按确定业务顺序暴露本次 use case 的全部事件。
pub trait ReplayableEntityChanged {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEvent>;
}

impl<E> ReplayableEntityChanged for CreatedEntityEvent<E> {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEvent> {
        vec![&self.event]
    }
}

impl<E> ReplayableEntityChanged for UpdatedEntityEvents<E> {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEvent> {
        self.events().iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Entity, EntityError, EntityFieldChange, LogEntryMetadata, LogEntrySequencer, TrackDiff,
        project_update_event_from_diff,
    };

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TestEntity {
        value: u64,
        lsn: u64,
        command_index: u32,
    }

    impl Entity for TestEntity {
        fn entity_id(&self) -> u64 {
            7
        }
        fn owner_id(&self) -> String {
            "owner".into()
        }
        fn op_id(&self) -> String {
            "operator".into()
        }
        fn lsn(&self) -> u64 {
            self.lsn
        }
        fn command_index(&self) -> u32 {
            self.command_index
        }
        fn created_at(&self) -> u64 {
            1
        }
        fn updated_at(&self) -> u64 {
            2
        }
        fn is_derived() -> bool {
            false
        }
        fn entity_type() -> u8 {
            9
        }
    }

    impl TrackDiff for TestEntity {
        const MAX_FIELD_CHANGES: usize = 1;

        fn diff(&self, other: &Self) -> Vec<EntityFieldChange> {
            vec![EntityFieldChange::new(
                "value",
                self.value.to_string(),
                other.value.to_string(),
            )]
        }

        fn track_update_event_from_into(
            &self,
            old: &Self,
            metadata: &LogEntryMetadata,
            event: &mut ReplayableDomainEvent,
        ) -> Result<(), EntityError> {
            project_update_event_from_diff(self, old, metadata, event)
        }
    }

    impl crate::fsm_v2::FsmKernel for TestEntity {
        type Command = u64;
        type Error = EntityError;

        fn derive_transition_into_unchecked(
            &self,
            metadata: &LogEntryMetadata,
            command: Self::Command,
            after: &mut Self,
        ) -> Result<(), Self::Error> {
            after.clone_from(self);
            after.value += command;
            after.lsn = metadata.lsn();
            after.command_index = metadata.command_index();
            Ok(())
        }

        fn event_type(_command: &Self::Command) -> u8 {
            3
        }
    }

    #[test]
    fn consecutive_transitions_preserve_order_and_final_after() {
        let first_before = TestEntity {
            value: 1,
            lsn: 10,
            command_index: 0,
        };
        let second_before = TestEntity {
            value: 3,
            lsn: 20,
            command_index: 1,
        };
        let mut changes = UpdatedEntityEvents::preallocated(first_before.clone(), 2, 1);

        changes
            .transition_from(
                &first_before,
                LogEntrySequencer::from_metadata_at(20, 1, 30, 0, "owner".into(), 2),
            )
            .unwrap();
        changes
            .transition_from(
                &second_before,
                LogEntrySequencer::from_metadata_at(20, 2, 30, 0, "owner".into(), 4),
            )
            .unwrap();

        assert_eq!(changes.after().value, 7);
        assert_eq!(changes.events().len(), 2);
        assert_eq!(changes.events()[0].previous_command_index, 0);
        assert_eq!(changes.events()[1].previous_command_index, 1);
        assert_eq!(changes.events()[0].command_index, 1);
        assert_eq!(changes.events()[1].command_index, 2);

        let capacity = changes.events[0].field_changes.capacity();
        changes.reset_events();
        assert!(changes.events().is_empty());
        assert_eq!(changes.events[0].field_changes.capacity(), capacity);
    }
}
