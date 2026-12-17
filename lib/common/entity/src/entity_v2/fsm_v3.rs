//! 使用预分配的 V7 事件记录已定序命令引起的实体更新。
//! 调用方持有 Bump，并在迁移前用 ReplayableDomainEventV7::new_in 分配字段和载荷缓冲区。
use bumpalo::Bump;

use crate::{
    Entity, EntityChangeTypeV7, EntityError, LogEntry, LogEntryMetadata, ReplayErrorV7,
    ReplayableDomainEventV7,
};

/// 实体负责业务迁移与字段写入，调用方通过 [`Fsm`] 执行受检迁移。
pub trait FsmKernel: Entity {
    type Command;
    type Error: From<EntityError> + From<ReplayErrorV7>;

    /// 单次迁移最多写入的变化字段数。
    const MAX_FIELD_CHANGES: usize;

    /// 根据当前实体和命令完整覆盖 after，不能依赖缓冲区原有内容。
    fn derive_transition_into_unchecked(
        &self,
        metadata: &LogEntryMetadata,
        command: Self::Command,
        after: &mut Self,
    ) -> Result<(), Self::Error>;

    /// 返回稳定、非零的业务事件码。
    fn event_type(command: &Self::Command) -> u8;

    /// 仅追加变化字段的旧值和新值，保留框架填写的事件头。
    fn write_changes(
        &self,
        after: &Self,
        event: &mut ReplayableDomainEventV7<&Bump>,
    ) -> Result<(), ReplayErrorV7>;
}

/// 所有实现 [`FsmKernel`] 的实体共享相同的检查和分配契约。
pub trait Fsm: FsmKernel {
    /// 成功时输出新状态和更新事件。失败时丢弃两者的内容，缓冲区可继续复用。
    fn transition_into(
        &self,
        command: LogEntry<Self::Command>,
        after: &mut Self,
        event: &mut ReplayableDomainEventV7<&Bump>,
    ) -> Result<(), Self::Error>;
}

impl<T: FsmKernel> Fsm for T {
    fn transition_into(
        &self,
        command: LogEntry<Self::Command>,
        after: &mut Self,
        event: &mut ReplayableDomainEventV7<&Bump>,
    ) -> Result<(), Self::Error> {
        #[cfg(feature = "allocation-contract")]
        let before = crate::harness::alloc_guard::snapshot_if_enabled();
        let result = transition(self, command, after, event);
        #[cfg(feature = "allocation-contract")]
        crate::harness::alloc_guard::assert_unchanged("fsm_v3::Fsm::transition_into", before);
        result
    }
}

fn transition<T: FsmKernel>(
    current: &T,
    command: LogEntry<T::Command>,
    after: &mut T,
    event: &mut ReplayableDomainEventV7<&Bump>,
) -> Result<(), T::Error> {
    let event_type = T::event_type(command.payload());
    if event_type == 0 {
        return Err(EntityError::InvalidEventType.into());
    }
    if event.field_capacity() < T::MAX_FIELD_CHANGES {
        return Err(EntityError::BufferExhausted.into());
    }

    let (metadata, payload) = command.into_parts();
    current.derive_transition_into_unchecked(&metadata, payload, after)?;
    let id = current.entity_id();
    if id != after.entity_id() {
        // EntityIdMismatch 需要分配两个 String。
        return Err(EntityError::Static("entity ID mismatch").into());
    }

    event.reset_header(current, &metadata, EntityChangeTypeV7::Updated);

    current.write_changes(after, event)?;
    let count = event.field_change_count();
    if count == 0 {
        return Err(EntityError::NoChangesDetected.into());
    }
    if count > T::MAX_FIELD_CHANGES {
        return Err(EntityError::BufferExhausted.into());
    }
    event.domain_event_type = event_type;
    Ok(())
}
