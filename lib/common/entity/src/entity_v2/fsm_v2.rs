use crate::{EntityError, LogEntry, LogEntryMetadata, ReplayableDomainEvent, TrackDiff};

/// FSM v2：只接受已定序 command envelope 的单一路径。
///
/// 该契约独立定义完整执行路径。实现方必须提供 v2 自己的无提交业务迁移入口；
/// 新调用方显式传入 [`LogEntry`]。
#[doc(hidden)]
pub trait FsmKernel: TrackDiff + Sized {
    type Command;
    type Error: From<EntityError>;

    fn derive_transition_into_unchecked(
        &self,
        metadata: &LogEntryMetadata,
        command: Self::Command,
        after: &mut Self,
    ) -> Result<(), Self::Error>;

    /// 返回 command 对应的稳定、非零业务事件码。
    fn event_type(command: &Self::Command) -> u8;
}

/// FSM v2 的受检公共契约。
///
/// 实现方只能实现 [`FsmKernel`]；本 trait 的 blanket implementation 固定公共入口，避免绕过
/// `allocation-contract` 检查。
pub trait Fsm: FsmKernel {
    /// 将迁移后实体写入调用方提供的缓冲区。
    fn derive_transition_into(
        &self,
        metadata: &LogEntryMetadata,
        command: Self::Command,
        after: &mut Self,
    ) -> Result<(), Self::Error> {
        #[cfg(feature = "allocation-contract")]
        {
            let before = crate::harness::alloc_guard::snapshot_if_enabled();
            let result = self.derive_transition_into_unchecked(metadata, command, after);
            crate::harness::alloc_guard::assert_unchanged("Fsm::derive_transition_into", before);
            result
        }
        #[cfg(not(feature = "allocation-contract"))]
        {
            self.derive_transition_into_unchecked(metadata, command, after)
        }
    }

    /// 使用调用方预分配的实体与事件缓冲区完成完整迁移。
    fn transition_into(
        &self,
        command: LogEntry<Self::Command>,
        after: &mut Self,
        replay_event: &mut ReplayableDomainEvent,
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
        after.track_update_event_from_into(self, &metadata, replay_event)?;
        replay_event.domain_event_type = event_type;
        Ok(())
    }
}

impl<T> Fsm for T where T: FsmKernel {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Entity, EntityFieldChange, LogEntrySequencer, ReplayableDomainEvent};

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TestEntity {
        value: u64,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Command {
        Change,
        NoChange,
        InvalidEventType,
    }

    impl Entity for TestEntity {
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

    impl FsmKernel for TestEntity {
        type Command = Command;
        type Error = EntityError;

        fn derive_transition_into_unchecked(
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
        TestEntity { value: 1 }
    }

    fn event_buffer() -> ReplayableDomainEvent {
        let mut event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
        event.field_changes.reserve(TestEntity::MAX_FIELD_CHANGES);
        event
    }

    #[test]
    fn transition_projects_all_log_fields_and_previous_position() {
        let before = entity();
        let mut after = before.clone();
        let mut event = event_buffer();
        before
            .transition_into(command(Command::Change), &mut after, &mut event)
            .unwrap();

        assert_eq!(after.value, 2);
        assert_eq!(event.domain_event_type, 1);
        assert_eq!((event.t, event.p), (4, 5));
        assert_eq!((event.lsn, event.command_index), (20, 6));
        assert_eq!((event.previous_lsn, event.previous_command_index), (10, 2));
        assert_eq!(event.logical_ts, 30);
    }

    #[test]
    fn transition_reuses_preallocated_event_buffer() {
        let before = entity();
        let mut after = before.clone();
        let mut event = event_buffer();
        before
            .transition_into(command(Command::Change), &mut after, &mut event)
            .unwrap();

        assert_eq!(after.value, 2);
        assert_eq!(event.domain_event_type, 1);
        assert_eq!(event.field_changes.len(), TestEntity::MAX_FIELD_CHANGES);
    }

    #[test]
    fn transition_rejects_zero_event_type_before_deriving() {
        let before = entity();
        let mut after = before.clone();
        let mut event = event_buffer();
        assert_eq!(
            before.transition_into(command(Command::InvalidEventType), &mut after, &mut event),
            Err(EntityError::Custom(
                "FSM event type must be non-zero".into()
            ))
        );
    }

    #[test]
    fn transition_rejects_unchanged_state() {
        let before = entity();
        let mut after = before.clone();
        let mut event = event_buffer();
        assert_eq!(
            before.transition_into(command(Command::NoChange), &mut after, &mut event),
            Err(EntityError::NoChangesDetected)
        );
    }

    #[test]
    fn transition_rejects_insufficient_field_capacity() {
        let before = entity();
        let mut after = before.clone();
        let mut event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
        assert_eq!(
            before.transition_into(command(Command::Change), &mut after, &mut event),
            Err(EntityError::Custom(
                "replay field change buffer capacity is insufficient".into()
            ))
        );
    }

    #[cfg(feature = "allocation-contract")]
    #[test]
    fn checked_transition_hook_rejects_heap_allocation() {
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct AllocatingEntity;

        impl Entity for AllocatingEntity {
            fn entity_id(&self) -> u64 {
                1
            }
            fn owner_id(&self) -> String {
                String::new()
            }
            fn op_id(&self) -> String {
                String::new()
            }
            fn lsn(&self) -> u64 {
                0
            }
            fn command_index(&self) -> u32 {
                0
            }
            fn created_at(&self) -> u64 {
                0
            }
            fn updated_at(&self) -> u64 {
                0
            }
            fn is_derived() -> bool {
                false
            }
            fn entity_type() -> u8 {
                1
            }
        }

        impl TrackDiff for AllocatingEntity {
            const MAX_FIELD_CHANGES: usize = 0;
            fn diff(&self, _other: &Self) -> Vec<EntityFieldChange> {
                Vec::new()
            }

            fn track_update_event_from_into(
                &self,
                _old_state: &Self,
                _metadata: &LogEntryMetadata,
                _event: &mut ReplayableDomainEvent,
            ) -> Result<(), EntityError> {
                Ok(())
            }
        }

        impl FsmKernel for AllocatingEntity {
            type Command = ();
            type Error = EntityError;

            fn derive_transition_into_unchecked(
                &self,
                _metadata: &LogEntryMetadata,
                _command: Self::Command,
                _after: &mut Self,
            ) -> Result<(), Self::Error> {
                std::hint::black_box(vec![1_u8]);
                Ok(())
            }

            fn event_type(_command: &Self::Command) -> u8 {
                1
            }
        }

        let metadata = LogEntryMetadata::new_at(0, 0, 1, 0, 0, 0, String::new());
        let before = AllocatingEntity;
        let mut after = AllocatingEntity;
        crate::harness::alloc_guard::reset();
        crate::harness::alloc_guard::enable();
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            before.derive_transition_into(&metadata, (), &mut after)
        }));
        crate::harness::alloc_guard::disable();
        assert!(panic.is_err(), "受检 FSM 入口必须捕获堆分配");
    }
}
