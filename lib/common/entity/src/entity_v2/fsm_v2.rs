use crate::{EntityError, LogEntry, TrackDiff};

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
        let (logical_ts, lsn, command_index) =
            (command.logical_ts(), command.lsn(), command.command_index());
        let (topic, partition) = (command.topic(), command.partition());
        let mut after = self.derive_transition(command)?;
        let mut replay_event = after.track_update_event_from_at(
            self,
            self.lsn(),
            self.command_index(),
            lsn,
            command_index,
            logical_ts,
        )?;
        replay_event.t = topic;
        replay_event.p = partition;
        replay_event.domain_event_type = event_type;

        after.append_event(replay_event);

        Ok(after)
    }
}
