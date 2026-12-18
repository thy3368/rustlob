use arrayvec::ArrayVec;

use crate::fsm_v4::FsmV4;
use crate::{Bump, EntityError, LogEntry, LogEntryMetadata, ReplayableDomainEventV7};

fn serialize_events<S: serde::Serializer>(
    events: &[ReplayableDomainEventV7<&Bump>],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(events)
}

/// 新建实体的 after truth 与按生成顺序排列的事件。
#[derive(serde::Serialize, Debug, Clone, PartialEq, Eq)]
pub struct CreatedEntityEvent<'a, E, const N: usize = 1> {
    after: E,
    #[serde(serialize_with = "serialize_events")]
    events: [ReplayableDomainEventV7<&'a Bump>; N],
}

impl<'a, E, const N: usize> CreatedEntityEvent<'a, E, N> {
    pub fn new(after: E, events: [ReplayableDomainEventV7<&'a Bump>; N]) -> Self {
        Self { after, events }
    }

    pub fn after(&self) -> &E {
        &self.after
    }

    pub fn after_mut(&mut self) -> &mut E {
        &mut self.after
    }

    pub fn events(&self) -> &[ReplayableDomainEventV7<&'a Bump>; N] {
        &self.events
    }
}

/// 一个实体在本次 use case 中的最终 after truth 与有序迁移事件。
#[derive(serde::Serialize, Debug, Clone, PartialEq, Eq)]
pub struct UpdatedEntityEvents<'a, E, const N: usize = 1> {
    after: E,
    #[serde(serialize_with = "serialize_events")]
    events: ArrayVec<ReplayableDomainEventV7<&'a Bump>, N>,
}

impl<'a, E, const N: usize> UpdatedEntityEvents<'a, E, N> {
    pub fn new(after: E, events: [ReplayableDomainEventV7<&'a Bump>; N]) -> Self {
        Self {
            after,
            events: events.into(),
        }
    }

    /// 仅初始化结果容器，事件由成功的迁移提供。
    pub fn empty(after: E) -> Self {
        Self {
            after,
            events: ArrayVec::new(),
        }
    }

    pub fn after(&self) -> &E {
        &self.after
    }
    pub fn after_mut(&mut self) -> &mut E {
        &mut self.after
    }
    pub fn events(&self) -> &[ReplayableDomainEventV7<&'a Bump>] {
        &self.events
    }

    pub fn reset_events(&mut self) {
        self.events.clear();
    }

    pub fn reset_from(&mut self, before: &E)
    where
        E: Clone,
    {
        self.after.clone_from(before);
        self.reset_events();
    }
}

impl<'a, E: FsmV4, const N: usize> UpdatedEntityEvents<'a, E, N> {
    pub fn transition_from_metadata(
        &mut self,
        arena: &'a Bump,
        before: &E,
        metadata: &LogEntryMetadata,
        command: E::Command,
    ) -> Result<(), E::Error> {
        self.transition_from(arena, before, LogEntry::new(*metadata, command))
    }

    /// 容量不足时不执行迁移。失败保留前一次提交的状态和事件。
    pub fn transition_from(
        &mut self,
        arena: &'a Bump,
        before: &E,
        command: LogEntry<E::Command>,
    ) -> Result<(), E::Error> {
        if self.events.is_full() {
            return Err(EntityError::BufferExhausted.into());
        }
        let (after, event) = before.transition(command, arena)?;
        self.events.push(event);
        self.after = after;
        Ok(())
    }
}

/// `StateChanged` 按确定业务顺序暴露本次 use case 的全部事件。
pub trait ReplayableEntityChanged {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEventV7<&Bump>>;
}

impl<'a, E, const N: usize> ReplayableEntityChanged for CreatedEntityEvent<'a, E, N> {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEventV7<&Bump>> {
        self.events.iter().collect()
    }
}

impl<'a, E, const N: usize> ReplayableEntityChanged for UpdatedEntityEvents<'a, E, N> {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEventV7<&Bump>> {
        self.events().iter().collect()
    }
}
