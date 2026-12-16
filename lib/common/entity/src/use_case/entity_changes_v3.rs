use crate::fsm_v2::Fsm;
use crate::{EntityError, LogEntry, LogEntryMetadata, ReplayableDomainEvent, TrackDiff};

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

    pub fn after_mut(&mut self) -> &mut E {
        &mut self.after
    }

    pub fn event(&self) -> &ReplayableDomainEvent {
        &self.event
    }

    pub fn overwrite(&mut self, after: &E, event: &ReplayableDomainEvent)
    where
        E: Clone,
    {
        self.after.clone_from(after);
        self.event.clone_from(event);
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

    /// 接管调用方在热路径外准备的事件 slots；初始时所有 slots 均未激活。
    pub fn from_event_slots(after: E, events: Vec<ReplayableDomainEvent>) -> Self {
        Self {
            after,
            events,
            active_event_count: 0,
        }
    }

    pub fn after(&self) -> &E {
        &self.after
    }

    pub fn after_mut(&mut self) -> &mut E {
        &mut self.after
    }

    pub fn events(&self) -> &[ReplayableDomainEvent] {
        self.events.get(..self.active_event_count).unwrap_or(&[])
    }

    /// 重置本次计算的提交位置，保留所有事件 slot 及字段容量。
    pub fn reset_events(&mut self) {
        self.active_event_count = 0;
    }

    /// 复用 after 与事件 slots 开始一次新的计算。
    pub fn reset_from(&mut self, before: &E)
    where
        E: Clone,
    {
        self.after.clone_from(before);
        self.reset_events();
    }

    /// 将当前 after 相对显式 before 的变化投影到下一个预分配 slot。
    ///
    /// 只有投影成功后才提交 active length；失败时该 slot 可被后续计算覆盖复用。
    pub fn project_update_from(
        &mut self,
        before: &E,
        metadata: &LogEntryMetadata,
    ) -> Result<(), EntityError>
    where
        E: TrackDiff,
    {
        let index = self.active_event_count;
        let event = self
            .events
            .get_mut(index)
            .ok_or(EntityError::BufferExhausted)?;
        self.after
            .track_update_event_from_into(before, metadata, event)?;
        self.active_event_count = index.checked_add(1).ok_or(EntityError::CapacityOverflow)?;
        Ok(())
    }
}

impl<'cmd, E: Fsm<'cmd>> UpdatedEntityEvents<E> {
    /// 使用已有日志元数据与预分配 event slot 原地完成一次 FSM 迁移。
    pub fn transition_from_metadata(
        &mut self,
        before: &E,
        metadata: &LogEntryMetadata,
        command: E::Command,
    ) -> Result<(), E::Error> {
        let event = self
            .events
            .get_mut(self.active_event_count)
            .ok_or_else(|| E::Error::from(EntityError::BufferExhausted))?;
        let event_type = E::event_type(&command);
        before.derive_transition_into(metadata, command, &mut self.after)?;
        self.after
            .track_update_event_from_into(before, metadata, event)?;
        event.domain_event_type = event_type;
        self.active_event_count = self
            .active_event_count
            .checked_add(1)
            .ok_or_else(|| E::Error::from(EntityError::CapacityOverflow))?;
        Ok(())
    }

    /// 使用下一个预分配 event slot 原地完成一次 FSM 迁移。
    pub fn transition_from(
        &mut self,
        before: &E,
        command: LogEntry<E::Command>,
    ) -> Result<(), E::Error> {
        let event = self
            .events
            .get_mut(self.active_event_count)
            .ok_or_else(|| E::Error::from(EntityError::BufferExhausted))?;
        before.transition_into(command, &mut self.after, event)?;
        self.active_event_count = self
            .active_event_count
            .checked_add(1)
            .ok_or_else(|| E::Error::from(EntityError::CapacityOverflow))?;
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
