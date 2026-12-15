use crate::{EntityError, LogEntry, LogEntryMetadata, TrackDiff};

/// FSM v2：只接受已定序 command envelope 的单一路径。
///
/// 该契约独立定义完整执行路径。实现方必须提供 v2 自己的无提交业务迁移入口；
/// 新调用方显式传入 [`LogEntry`]。
pub trait Fsm: TrackDiff + Sized {
    type Command;
    type Error: From<EntityError>;

    /// 基于当前实体只读推导迁移后的完整实体。
    ///
    /// 实现不得修改当前实体、发布事件或产生外部副作用。
    #[doc(hidden)]
    fn derive_transition(
        &self,
        metadata: &LogEntryMetadata,
        command: Self::Command,
    ) -> Result<Self, Self::Error>;

    /// 将迁移后实体写入调用方提供的缓冲区。
    ///
    /// 默认实现兼容现有分配式迁移；低延迟实体可以覆盖该方法以复用 `after` 内部容量。
    #[doc(hidden)]
    fn derive_transition_into(
        &self,
        metadata: &LogEntryMetadata,
        command: Self::Command,
        after: &mut Self,
    ) -> Result<(), Self::Error> {
        *after = self.derive_transition(metadata, command)?;
        Ok(())
    }

    /// 返回 command 对应的稳定、非零业务事件码。
    fn event_type(command: &Self::Command) -> u8;

    /// 先纯计算 after entity，再将 replay event 追加到实体历史；原实体始终保持不变。
    ///
    /// replay event 的 `topic` 和 `partition` 以已定序 command metadata 为权威来源，
    /// 不使用实体自身的 shard 覆盖日志路由。
    fn transition(&self, command: LogEntry<Self::Command>) -> Result<Self, Self::Error> {
        let event_type = Self::event_type(command.payload());
        if event_type == 0 {
            return Err(EntityError::Custom("FSM event type must be non-zero".into()).into());
        }
        let (metadata, payload) = command.into_parts();
        let mut after = self.derive_transition(&metadata, payload)?;
        let mut replay_event = after.track_update_event_from(self, &metadata)?;
        replay_event.domain_event_type = event_type;

        after.append_event(replay_event);

        Ok(after)
    }

    /// 使用调用方预分配的实体与事件缓冲区完成完整迁移。
    fn transition_into(
        &self,
        command: LogEntry<Self::Command>,
        after: &mut Self,
        replay_event: crate::ReplayableDomainEvent,
    ) -> Result<(), Self::Error> {
        let event_type = Self::event_type(command.payload());
        if event_type == 0 {
            return Err(EntityError::Custom("FSM event type must be non-zero".into()).into());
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
    use super::*;
    use crate::{Entity, EntityFieldChange, LogEntrySequencer, ReplayableDomainEvent, Shard};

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

    impl Shard for TestEntity {
        fn partition(&self) -> u8 {
            0
        }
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
        fn diff(&self, other: &Self) -> Vec<EntityFieldChange> {
            (self.value != other.value)
                .then(|| {
                    EntityFieldChange::new("value", self.value.to_string(), other.value.to_string())
                })
                .into_iter()
                .collect()
        }
    }

    impl Fsm for TestEntity {
        type Command = Command;
        type Error = EntityError;

        fn derive_transition(
            &self,
            _metadata: &LogEntryMetadata,
            command: Self::Command,
        ) -> Result<Self, Self::Error> {
            let mut after = self.clone();
            if command == Command::Change {
                after.value += 1;
            }
            Ok(after)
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
        let after = entity().transition(command(Command::Change)).unwrap();
        let event = after.replay_events().last().unwrap();

        assert_eq!(after.value, 2);
        assert_eq!(event.domain_event_type, 1);
        assert_eq!((event.t, event.p), (4, 5));
        assert_eq!((event.lsn, event.command_index), (20, 6));
        assert_eq!((event.previous_lsn, event.previous_command_index), (10, 2));
        assert_eq!(event.logical_ts, 30);
    }

    #[test]
    fn transition_rejects_zero_event_type_before_deriving() {
        assert_eq!(
            entity().transition(command(Command::InvalidEventType)),
            Err(EntityError::Custom(
                "FSM event type must be non-zero".into()
            ))
        );
    }

    #[test]
    fn transition_rejects_unchanged_state() {
        assert_eq!(
            entity().transition(command(Command::NoChange)),
            Err(EntityError::NoChangesDetected)
        );
    }
}
