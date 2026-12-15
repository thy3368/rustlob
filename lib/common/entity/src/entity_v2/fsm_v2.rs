use crate::{EntityError, LogEntry, ReplayEventMetadata, TrackDiff};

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
    fn derive_transition(&self, command: LogEntry<Self::Command>) -> Result<Self, Self::Error>;

    /// 将迁移后实体写入调用方提供的缓冲区。
    ///
    /// 默认实现兼容现有分配式迁移；低延迟实体可以覆盖该方法以复用 `after` 内部容量。
    #[doc(hidden)]
    fn derive_transition_into(
        &self,
        command: LogEntry<Self::Command>,
        after: &mut Self,
    ) -> Result<(), Self::Error> {
        *after = self.derive_transition(command)?;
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
        let metadata = ReplayEventMetadata::from_log_attr(&command);
        let mut after = self.derive_transition(command)?;
        let mut replay_event = after.track_update_event_from(self, metadata)?;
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
        let metadata = ReplayEventMetadata::from_log_attr(&command);
        self.derive_transition_into(command, after)?;
        let mut replay_event = replay_event;
        after.track_update_event_from_into(self, metadata, &mut replay_event)?;
        replay_event.domain_event_type = event_type;
        after.append_event(replay_event);
        Ok(())
    }
}
