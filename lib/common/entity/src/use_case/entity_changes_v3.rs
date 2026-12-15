use crate::fsm_v2::Fsm;
use crate::{Entity, LogEntry, ReplayableDomainEvent};

/// 新建实体的 after truth。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedEntityEvent<E> {
    after: E,
}

impl<E> CreatedEntityEvent<E> {
    pub fn new(after: E) -> Self {
        Self { after }
    }
    pub fn after(&self) -> &E {
        &self.after
    }
}

/// 一个实体在本次 use case 中的最终 after truth。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdatedEntityEvents<E> {
    after: E,
}

impl<E> UpdatedEntityEvents<E> {
    /// 保存本次 use case 的最终 after truth。
    pub fn new(after: E) -> Self {
        Self { after }
    }
    pub fn after(&self) -> &E {
        &self.after
    }
}

impl<E: Fsm> UpdatedEntityEvents<E> {
    /// 取出预先放入 after truth 的一次性 replay event 缓冲。
    pub fn take_transition_event_buffer(&mut self) -> Option<ReplayableDomainEvent> {
        self.after.take_transition_event_buffer()
    }

    /// 使用调用方提供的 after truth 与 replay event 缓冲原地完成 FSM 迁移。
    pub fn transition_from(
        &mut self,
        before: &E,
        command: LogEntry<E::Command>,
        replay_event: ReplayableDomainEvent,
    ) -> Result<(), E::Error> {
        before.transition_into(command, &mut self.after, replay_event)
    }
}

/// `StateChanged` 按确定业务顺序暴露本次 use case 的全部事件。
pub trait ReplayableEntityChanged {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEvent>;
}

impl<E: Entity> ReplayableEntityChanged for CreatedEntityEvent<E> {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEvent> {
        self.after.replay_events().iter().collect()
    }
}

impl<E: Entity> ReplayableEntityChanged for UpdatedEntityEvents<E> {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEvent> {
        self.after.replay_events().iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TestEntity {
        id: u64,
        replay_events: Vec<ReplayableDomainEvent>,
    }

    impl Entity for TestEntity {
        fn append_event(&mut self, event: ReplayableDomainEvent) {
            self.replay_events.push(event);
        }
        fn replay_events(&self) -> &[ReplayableDomainEvent] {
            &self.replay_events
        }
        fn clear_replay_events(&mut self) {
            self.replay_events.clear();
        }
        fn entity_id(&self) -> u64 {
            self.id
        }
        fn owner_id(&self) -> String {
            String::new()
        }
        fn op_id(&self) -> String {
            String::new()
        }
        fn lsn(&self) -> u64 {
            10
        }
        fn command_index(&self) -> u32 {
            1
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
            2
        }
    }

    fn entity() -> TestEntity {
        TestEntity {
            id: 7,
            replay_events: Vec::new(),
        }
    }

    #[test]
    fn created_entity_exposes_events_appended_to_after_truth() {
        let mut after = entity();
        after.append_event(ReplayableDomainEvent::new_at(
            0, 0, 20, 0, 0, 10, 1, 7, 2, 1,
        ));
        let changes = CreatedEntityEvent::new(after.clone());

        assert_eq!(changes.after(), &after);
        assert_eq!(
            changes.replayable_events(),
            after.replay_events().iter().collect::<Vec<_>>()
        );
    }

    #[test]
    fn updated_entity_preserves_after_truth() {
        let mut after = entity();
        after.append_event(ReplayableDomainEvent::new_at(0, 0, 2, 0, 0, 10, 1, 7, 2, 1));
        let changes = UpdatedEntityEvents::new(after.clone());
        assert_eq!(changes.after(), &after);
    }

    #[test]
    fn updated_entity_exposes_all_transient_events() {
        let mut after = entity();
        after.append_event(ReplayableDomainEvent::new_at(0, 0, 1, 0, 0, 10, 0, 7, 2, 1));
        after.append_event(ReplayableDomainEvent::new_at(0, 0, 2, 0, 0, 10, 1, 7, 2, 1));

        let changes = UpdatedEntityEvents::new(after);
        assert_eq!(changes.replayable_events().len(), 2);
        assert_eq!(changes.replayable_events()[0].command_index, 0);
        assert_eq!(changes.replayable_events()[1].command_index, 1);
    }
}
