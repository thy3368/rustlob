use crate::{EntityError, LogEntry, LogEntryMetadata, ReplayableDomainEvent, TrackDiff};

/// FSM v2：只接受已定序 command envelope 的单一路径。
///
/// 该契约独立定义完整执行路径。实现方必须提供 v2 自己的无提交业务迁移入口；
/// 新调用方显式传入 [`LogEntry`]。
pub trait Fsm: TrackDiff + Sized {
    type Command;
    type Error: From<EntityError>;

    /// 将迁移后实体写入调用方提供的缓冲区。
    #[doc(hidden)]
    fn derive_transition_into(
        &self,
        metadata: &LogEntryMetadata,
        command: Self::Command,
        after: &mut Self,
    ) -> Result<(), Self::Error>;

    /// 返回 command 对应的稳定、非零业务事件码。
    fn event_type(command: &Self::Command) -> u8;

    /// 在热路径外准备可复用的 after entity 与 replay event 缓冲区。
    fn prepare_transition_buffers(&self) -> (Self, ReplayableDomainEvent) {
        let mut after = self.clone();
        after.reserve_replay_events(1);
        let mut event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
        event.field_changes.reserve(Self::MAX_FIELD_CHANGES);
        (after, event)
    }

    /// 从 after entity 中取出调用方预先放入的空 replay event 缓冲。
    fn take_transition_event_buffer(&mut self) -> Option<ReplayableDomainEvent> {
        None
    }

    /// 使用调用方预分配的实体与事件缓冲区完成完整迁移。
    fn transition_into(
        &self,
        command: LogEntry<Self::Command>,
        after: &mut Self,
        replay_event: ReplayableDomainEvent,
    ) -> Result<(), Self::Error> {
        let event_type = Self::event_type(command.payload());
        if event_type == 0 {
            return Err(EntityError::Custom("FSM event type must be non-zero".into()).into());
        }
        if replay_event.field_changes.capacity() < Self::MAX_FIELD_CHANGES {
            return Err(EntityError::Custom(
                "replay field change buffer capacity is insufficient".into(),
            )
            .into());
        }
        let (metadata, payload) = command.into_parts();
        self.derive_transition_into(&metadata, payload, after)?;
        let mut replay_event = replay_event;
        after.track_update_event_from_into(self, &metadata, &mut replay_event)?;
        replay_event.domain_event_type = event_type;
        after.append_event(replay_event);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::mem::size_of;

    use bumpalo::Bump;

    use super::*;
    use crate::{Entity, EntityFieldChange, LogEntrySequencer, ReplayableDomainEvent};

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TestEntity {
        value: u64,
        events: Vec<ReplayableDomainEvent>,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Command {
        Change,
        NoChange,
        InvalidEventType,
    }

    impl Entity for TestEntity {
        fn append_event(&mut self, event: ReplayableDomainEvent) {
            self.events.push(event);
        }

        fn replay_events(&self) -> &[ReplayableDomainEvent] {
            &self.events
        }

        fn clear_replay_events(&mut self) {
            self.events.clear();
        }

        fn reserve_replay_events(&mut self, additional: usize) {
            self.events.reserve(additional);
        }

        fn entity_id(&self) -> u64 {
            1
        }

        fn owner_id(&self) -> String {
            "owner".into()
        }

        fn op_id(&self) -> String {
            "operator".into()
        }

        fn lsn(&self) -> u64 {
            10
        }

        fn command_index(&self) -> u32 {
            2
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
            3
        }
    }

    impl TrackDiff for TestEntity {
        const MAX_FIELD_CHANGES: usize = 1;

        fn diff(&self, other: &Self) -> Vec<EntityFieldChange> {
            (self.value != other.value)
                .then(|| {
                    EntityFieldChange::new("value", self.value.to_string(), other.value.to_string())
                })
                .into_iter()
                .collect()
        }
        fn track_update_event_from_into(
            &self,
            old: &Self,
            metadata: &LogEntryMetadata,
            event: &mut ReplayableDomainEvent,
        ) -> Result<(), EntityError> {
            crate::project_update_event_from_diff(self, old, metadata, event)
        }
    }

    impl Fsm for TestEntity {
        type Command = Command;
        type Error = EntityError;

        fn derive_transition_into(
            &self,
            _metadata: &LogEntryMetadata,
            command: Self::Command,
            after: &mut Self,
        ) -> Result<(), Self::Error> {
            after.clone_from(self);
            if command == Command::Change {
                after.value += 1;
            }
            Ok(())
        }

        fn event_type(command: &Self::Command) -> u8 {
            u8::from(command != &Command::InvalidEventType)
        }
    }

    fn command(payload: Command) -> LogEntry<Command> {
        LogEntrySequencer::from_metadata_with_topic_at(4, 5, 20, 6, 30, 40, "owner".into(), payload)
    }

    fn entity() -> TestEntity {
        TestEntity {
            value: 1,
            events: Vec::new(),
        }
    }

    #[test]
    fn transition_projects_all_log_fields_and_previous_position() {
        let before = entity();
        let (mut after, event_buffer) = before.prepare_transition_buffers();
        before
            .transition_into(command(Command::Change), &mut after, event_buffer)
            .unwrap();
        let event = after.replay_events().last().unwrap();

        assert_eq!(after.value, 2);
        assert_eq!(event.domain_event_type, 1);
        assert_eq!((event.t, event.p), (4, 5));
        assert_eq!((event.lsn, event.command_index), (20, 6));
        assert_eq!((event.previous_lsn, event.previous_command_index), (10, 2));
        assert_eq!(event.logical_ts, 30);
    }

    #[test]
    fn bump_workspace_reuses_preallocated_arena_and_transition_buffers() {
        let before = entity();
        let arena = Bump::with_capacity(size_of::<(TestEntity, ReplayableDomainEvent)>());
        let allocated_bytes = arena.allocated_bytes();

        let (after, event_buffer) = arena.alloc_with(|| before.prepare_transition_buffers());

        assert_eq!(arena.allocated_bytes(), allocated_bytes);
        assert!(after.events.capacity() >= 1);
        assert!(event_buffer.field_changes.capacity() >= TestEntity::MAX_FIELD_CHANGES);

        let event_buffer = std::mem::replace(
            event_buffer,
            ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0),
        );
        before
            .transition_into(command(Command::Change), after, event_buffer)
            .unwrap();

        assert_eq!(after.value, 2);
        let event = after.replay_events().last().unwrap();
        assert_eq!(event.domain_event_type, 1);
        assert_eq!(event.field_changes.len(), TestEntity::MAX_FIELD_CHANGES);
    }

    #[test]
    fn transition_rejects_zero_event_type_before_deriving() {
        let before = entity();
        let (mut after, event_buffer) = before.prepare_transition_buffers();
        assert_eq!(
            before.transition_into(command(Command::InvalidEventType), &mut after, event_buffer),
            Err(EntityError::Custom(
                "FSM event type must be non-zero".into()
            ))
        );
    }

    #[test]
    fn transition_rejects_unchanged_state() {
        let before = entity();
        let (mut after, event_buffer) = before.prepare_transition_buffers();
        assert_eq!(
            before.transition_into(command(Command::NoChange), &mut after, event_buffer),
            Err(EntityError::NoChangesDetected)
        );
    }

    #[test]
    fn transition_rejects_insufficient_field_capacity() {
        let before = entity();
        let mut after = before.clone();
        after.reserve_replay_events(1);
        let event_buffer = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
        assert_eq!(
            before.transition_into(command(Command::Change), &mut after, event_buffer),
            Err(EntityError::Custom(
                "replay field change buffer capacity is insufficient".into()
            ))
        );
    }
}
