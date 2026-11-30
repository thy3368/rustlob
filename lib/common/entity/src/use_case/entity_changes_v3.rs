use crate::{Entity, ReplayableDomainEvent};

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
    first_new_event_index: usize,
}

impl<E: Entity> UpdatedEntityEvents<E> {
    /// 保存 after truth，并验证其事件历史恰好延续自 before。
    pub fn from_transition(before: &E, after: E) -> Result<Self, crate::EntityError> {
        let first_new_event_index = before.replay_events().len();
        let after_events = after.replay_events();
        if after_events.len() < first_new_event_index {
            return Err(crate::EntityError::Custom(
                "updated entity replay history was shortened".to_owned(),
            ));
        }
        let after_prefix = after_events.get(..first_new_event_index).ok_or_else(|| {
            crate::EntityError::Custom("updated entity replay history was shortened".to_owned())
        })?;
        if after_prefix != before.replay_events() {
            return Err(crate::EntityError::Custom(
                "updated entity replay history diverged from before".to_owned(),
            ));
        }
        if after_events.len() == first_new_event_index {
            return Err(crate::EntityError::NoChangesDetected);
        }
        Ok(Self {
            after,
            first_new_event_index,
        })
    }
    pub fn after(&self) -> &E {
        &self.after
    }
}

/// `StateChanged` 按确定业务顺序暴露本次 use case 的全部事件。
pub trait ReplayableEntityChanges {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEvent>;
}

impl<E: Entity> ReplayableEntityChanges for CreatedEntityEvent<E> {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEvent> {
        self.after.replay_events().iter().collect()
    }
}

impl<E: Entity> ReplayableEntityChanges for UpdatedEntityEvents<E> {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEvent> {
        self.after
            .replay_events()
            .get(self.first_new_event_index..)
            .unwrap_or_default()
            .iter()
            .collect()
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

    impl crate::Shard for TestEntity {
        fn partition(&self) -> u8 {
            0
        }
    }

    impl Entity for TestEntity {
        fn append_event(&mut self, event: ReplayableDomainEvent) {
            self.replay_events.push(event);
        }
        fn replay_events(&self) -> &[ReplayableDomainEvent] {
            &self.replay_events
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
        let before = entity();
        let mut after = before.clone();
        after.append_event(ReplayableDomainEvent::new_at(0, 0, 2, 0, 0, 10, 1, 7, 2, 1));
        let changes = UpdatedEntityEvents::from_transition(&before, after.clone()).unwrap();
        assert_eq!(changes.after(), &after);
    }

    #[test]
    fn updated_transition_exposes_only_new_events() {
        let mut before = entity();
        before.append_event(ReplayableDomainEvent::new_at(0, 0, 1, 0, 0, 10, 0, 7, 2, 1));
        let mut after = before.clone();
        after.append_event(ReplayableDomainEvent::new_at(0, 0, 2, 0, 0, 10, 1, 7, 2, 1));

        let changes = UpdatedEntityEvents::from_transition(&before, after).unwrap();
        assert_eq!(changes.replayable_events().len(), 1);
        assert_eq!(changes.replayable_events()[0].command_index, 1);
    }

    #[test]
    fn updated_transition_rejects_shortened_history() {
        let mut before = entity();
        before.append_event(ReplayableDomainEvent::new_at(0, 0, 1, 0, 0, 10, 0, 7, 2, 1));
        assert!(UpdatedEntityEvents::from_transition(&before, entity()).is_err());
    }

    #[test]
    fn updated_transition_rejects_diverged_history() {
        let mut before = entity();
        before.append_event(ReplayableDomainEvent::new_at(0, 0, 1, 0, 0, 10, 0, 7, 2, 1));
        let mut after = entity();
        after.append_event(ReplayableDomainEvent::new_at(0, 0, 9, 0, 0, 10, 0, 7, 2, 1));
        after.append_event(ReplayableDomainEvent::new_at(0, 0, 2, 0, 0, 10, 1, 7, 2, 1));
        assert!(UpdatedEntityEvents::from_transition(&before, after).is_err());
    }

    #[test]
    fn updated_transition_rejects_no_new_event() {
        let before = entity();
        assert_eq!(
            UpdatedEntityEvents::from_transition(&before, before.clone()),
            Err(crate::EntityError::NoChangesDetected)
        );
    }
}
