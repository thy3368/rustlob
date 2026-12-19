//! 用 V7 事件记录已定序命令引起的实体更新。
//! 调用方按批次预留 [`Bump`] 空间，在所有事件用完后统一重置。
use bumpalo::Bump;

use crate::{
    Entity, EntityChangeTypeV7, EntityError, LogEntry, LogEntryMetadata, ReplayErrorV7,
    ReplayableDomainEventV7,
};

/// 实体负责业务迁移与字段写入，调用方通过 [`FsmV4`] 执行受检迁移。
pub trait FsmKernelV4: Entity {
    type Command;
    type Error: From<EntityError> + From<ReplayErrorV7>;

    /// 单次迁移最多写入的变化字段数。
    const MAX_FIELD_CHANGES: usize;

    /// 单次迁移中载荷区的字节上限。字符串、字节串及 V7 的 128 位数均计入旧值和新值。
    const MAX_PAYLOAD_BYTES: usize;

    /// 根据当前实体和命令推导新状态。
    fn derive_transition_unchecked(
        &self,
        metadata: &LogEntryMetadata,
        command: Self::Command,
    ) -> Result<Self, Self::Error>;

    /// 返回稳定、非零的业务事件码。
    fn event_type(command: &Self::Command) -> u8;

    /// 仅追加变化字段的旧值和新值，保留框架填写的事件头。
    fn write_changes(
        &self,
        after: &Self,
        event: &mut ReplayableDomainEventV7<&Bump>,
    ) -> Result<(), ReplayErrorV7>;
}

/// 统一检查实体迁移和零分配契约。
pub trait FsmV4: FsmKernelV4 {
    /// 返回新状态和仅借用 arena 的更新事件。写入失败也可能消耗 arena 空间。
    fn transition<'a>(
        &self,
        command: LogEntry<Self::Command>,
        arena: &'a Bump,
    ) -> Result<(Self, ReplayableDomainEventV7<&'a Bump>), Self::Error> {
        #[cfg(feature = "allocation-contract")]
        let before = crate::harness::alloc_guard::snapshot_if_enabled();
        let result = transition(self, command, arena);
        #[cfg(feature = "allocation-contract")]
        crate::harness::alloc_guard::assert_unchanged("fsm_v4::FsmV4::transition", before);
        result
    }
}

impl<T: FsmKernelV4> FsmV4 for T {}

fn transition<'a, T: FsmKernelV4>(
    current: &T,
    command: LogEntry<T::Command>,
    arena: &'a Bump,
) -> Result<(T, ReplayableDomainEventV7<&'a Bump>), T::Error> {
    let event_type = T::event_type(command.payload());
    if event_type == 0 {
        return Err(EntityError::InvalidEventType.into());
    }

    let (metadata, payload) = command.into_parts();
    let after = current.derive_transition_unchecked(&metadata, payload)?;
    if current.entity_id() != after.entity_id() {
        // EntityIdMismatch 需要分配两个 String。
        return Err(EntityError::Static("entity ID mismatch".into()).into());
    }

    // new_in 预留字段和载荷，完整事件头由 reset_header 统一填写。
    let mut event = ReplayableDomainEventV7::new_in(
        arena,
        T::MAX_FIELD_CHANGES,
        T::MAX_PAYLOAD_BYTES,
        0,
        0,
        0,
        0,
        0,
        0,
    )?;
    event.reset_header(current, &metadata, EntityChangeTypeV7::Updated);

    current.write_changes(&after, &mut event)?;
    let count = event.field_change_count();
    if count == 0 {
        return Err(EntityError::NoChangesDetected.into());
    }
    if count > T::MAX_FIELD_CHANGES {
        return Err(EntityError::BufferExhausted.into());
    }
    event.domain_event_type = event_type;
    Ok((after, event))
}
