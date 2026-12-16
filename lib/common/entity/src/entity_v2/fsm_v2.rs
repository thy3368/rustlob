use crate::{EntityError, LogEntry, LogEntryMetadata, ReplayableDomainEvent, TrackDiff};

/// FSM v2：只接受已定序 command envelope 的单一路径。
///
/// 该契约独立定义完整执行路径。实现方必须提供 v2 自己的无提交业务迁移入口；
/// 命令可以在 `'cmd` 期间借用输入切片，复制命令不会复制切片内容。
/// 新调用方显式传入 [`LogEntry`]。
#[doc(hidden)]
pub trait FsmKernel<'cmd>: TrackDiff + Sized {
    type Command: Copy;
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
pub trait Fsm<'cmd>: FsmKernel<'cmd> {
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
            return Err(EntityError::InvalidEventType.into());
        }
        if replay_event.field_changes.capacity() < Self::MAX_FIELD_CHANGES {
            return Err(EntityError::BufferExhausted.into());
        }
        let (metadata, payload) = command.into_parts();
        self.derive_transition_into(&metadata, payload, after)?;
        after.track_update_event_from_into(self, &metadata, replay_event)?;
        replay_event.domain_event_type = event_type;
        Ok(())
    }
}

impl<'cmd, T> Fsm<'cmd> for T where T: FsmKernel<'cmd> {}
