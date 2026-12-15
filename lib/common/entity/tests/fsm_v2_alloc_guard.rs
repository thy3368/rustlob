use std::mem::{replace, size_of};

use bumpalo::Bump;
use entity::fsm_v2::Fsm;
use entity::harness::alloc_guard::{self, Guard};
use entity::{
    finish_update_event, Entity, EntityChangeType, EntityError, EntityFieldChange, LogEntry,
    LogEntryMetadata, LogEntrySequencer, ReplayFieldChange, ReplayableDomainEvent, TrackDiff,
};

#[global_allocator]
static GLOBAL: Guard = Guard;

const TRANSITION_COUNT: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
struct TestEntity {
    value: u64,
    events: Vec<ReplayableDomainEvent>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Change;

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

    fn reserve_replay_events(&mut self, additional: usize) {
        self.events.reserve(additional);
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
    const MAX_FIELD_CHANGES: usize = 1;

    fn diff(&self, other: &Self) -> Vec<EntityFieldChange> {
        (self.value != other.value)
            .then(|| {
                EntityFieldChange::new("value", self.value.to_string(), other.value.to_string())
            })
            .into_iter()
            .collect()
    }

    fn track_update_event_from_into(
        &self,
        old_state: &Self,
        metadata: &LogEntryMetadata,
        event: &mut ReplayableDomainEvent,
    ) -> Result<(), EntityError> {
        event.domain_event_type = 0;
        event.t = metadata.topic();
        event.p = metadata.partition();
        event.lsn = metadata.lsn();
        event.command_index = metadata.command_index();
        event.entity_id = self.entity_id();
        event.entity_type = Self::entity_type();
        event.previous_lsn = old_state.lsn();
        event.previous_command_index = old_state.command_index();
        event.logical_ts = metadata.logical_ts();
        event.change_type = EntityChangeType::Updated.as_tag();
        event.field_changes.clear();
        if self.value != old_state.value {
            event.field_changes.push(ReplayFieldChange::new(
                ReplayFieldChange::field_name_from_str("value"),
                b"1",
                b"2",
                0,
            ));
        }
        finish_update_event::<Self>(event)
    }
}

impl Fsm for TestEntity {
    type Command = Change;
    type Error = EntityError;

    fn derive_transition_into(
        &self,
        _metadata: &LogEntryMetadata,
        _command: Self::Command,
        after: &mut Self,
    ) -> Result<(), Self::Error> {
        after.value += 1;
        Ok(())
    }

    fn event_type(_command: &Self::Command) -> u8 {
        7
    }
}

#[test]
/// 一次性把所有的mem分配完
fn one_hundred_transitions_reuse_arena_and_buffers_without_allocating() {
    let before = TestEntity {
        value: 1,
        events: Vec::new(),
    };
    let arena_capacity = size_of::<(TestEntity, ReplayableDomainEvent)>()
        .checked_mul(TRANSITION_COUNT)
        .expect("workspace arena capacity 应可表示");
    let arena = Bump::with_capacity(arena_capacity);
    let workspaces =
        arena.alloc_slice_fill_with(TRANSITION_COUNT, |_| before.prepare_transition_buffers());
    let commands: Vec<LogEntry<Change>> = (0..TRANSITION_COUNT)
        .map(|_| {
            LogEntrySequencer::from_metadata_with_topic_at(
                4,
                5,
                20,
                6,
                30,
                40,
                "owner".into(),
                Change,
            )
        })
        .collect();
    let allocated_bytes = arena.allocated_bytes();

    alloc_guard::enable();
    entity::assert_zero_alloc!({
        for ((after, replay_event), command) in workspaces.iter_mut().zip(commands) {
            let event = replace(
                replay_event,
                ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0),
            );
            before
                .transition_into(command, after, event)
                .expect("预分配 transition 应成功");
        }
    });
    alloc_guard::disable();

    assert_eq!(arena.allocated_bytes(), allocated_bytes);
    assert!(
        workspaces
            .iter()
            .all(|(after, _)| after.value == 2 && after.events.len() == 1)
    );
    let (final_after, _) = workspaces.last().expect("最终 workspace 应存在");
    let event = final_after.events.last().expect("最终 replay event 应保留");
    assert_eq!(event.domain_event_type, 7);
    assert_eq!(event.field_changes.len(), TestEntity::MAX_FIELD_CHANGES);
    assert_eq!((event.t, event.p), (4, 5));
    assert_eq!((event.lsn, event.command_index), (20, 6));
    assert_eq!((event.previous_lsn, event.previous_command_index), (10, 2));
    assert_eq!(event.logical_ts, 30);
}
