use entity::harness::alloc_guard::{self, Guard};
use entity::{
    Entity, EntityChangeType, EntityError, EntityFieldChange, LogEntry, LogEntryMetadata,
    LogEntrySequencer, ReplayFieldChange, ReplayableDomainEvent, TrackDiff, UpdatedEntityEvents,
    finish_update_event,
};

#[global_allocator]
static GLOBAL: Guard = Guard;

#[test]
fn allocation_guard_is_installed() {
    entity::harness::alloc_guard::AllocationProbe::assert_installed();
}

const TRANSITION_COUNT: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TestEntity {
    value: u64,
}

#[derive(Debug, PartialEq, Eq)]
struct Change;

impl Entity for TestEntity {
    fn entity_id(&self) -> u64 {
        1
    }

    fn owner_id(&self) -> entity::PartyId {
        entity::PartyId::new("owner").unwrap()
    }

    fn op_id(&self) -> entity::PartyId {
        entity::PartyId::new("operator").unwrap()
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

impl entity::fsm_v2::FsmKernel for TestEntity {
    type Command = Change;
    type Error = EntityError;

    fn derive_transition_into_unchecked(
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
    let before = TestEntity { value: 1 };
    let mut workspaces: Vec<_> = (0..TRANSITION_COUNT)
        .map(|_| {
            let mut event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
            event.field_changes.reserve(TestEntity::MAX_FIELD_CHANGES);
            UpdatedEntityEvents::from_event_slots(before.clone(), vec![event])
        })
        .collect();
    let commands: Vec<LogEntry<Change>> = (0..TRANSITION_COUNT)
        .map(|_| {
            LogEntrySequencer::from_metadata_with_topic_at(
                4,
                5,
                20,
                6,
                30,
                40,
                entity::PartyId::new("owner").unwrap(),
                Change,
            )
        })
        .collect();
    alloc_guard::enable();
    entity::assert_zero_alloc!({
        for (changes, command) in workspaces.iter_mut().zip(commands) {
            changes
                .transition_from(&before, command)
                .expect("预分配 transition 应成功");
        }
    });
    alloc_guard::disable();

    assert!(
        workspaces
            .iter()
            .all(|changes| changes.after().value == 2 && changes.events().len() == 1)
    );
    let final_changes = workspaces.last().expect("最终 workspace 应存在");
    let event = final_changes
        .events()
        .last()
        .expect("最终 replay event 应保留");
    assert_eq!(event.domain_event_type, 7);
    assert_eq!(event.field_changes.len(), TestEntity::MAX_FIELD_CHANGES);
    assert_eq!((event.t, event.p), (4, 5));
    assert_eq!((event.lsn, event.command_index), (20, 6));
    assert_eq!((event.previous_lsn, event.previous_command_index), (10, 2));
    assert_eq!(event.logical_ts, 30);
}

#[test]
fn projection_preserves_previous_command_within_one_log_entry() {
    let before = TestEntity { value: 1 };
    let after = TestEntity { value: 2 };
    let metadata = LogEntryMetadata::new_at(4, 5, 10, 3, 30, 1, before.owner_id());
    let mut slot = before.track_create_event(&metadata).unwrap();
    assert_eq!((slot.previous_lsn, slot.previous_command_index), (0, 0));
    entity::prepare_update_event(&after, &before, &metadata, &mut slot).unwrap();
    let update = after.track_update_event_from(&before, &metadata).unwrap();
    let delete = before.track_delete_event(&metadata).unwrap();
    for event in [slot, update, delete] {
        assert_eq!((event.previous_lsn, event.previous_command_index), (10, 2));
        assert_eq!((event.lsn, event.command_index), (10, 3));
    }
}
