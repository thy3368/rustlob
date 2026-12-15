use common_entity::{
    EntityError, LogEntry, LogEntryMetadata, ReplayableChanges, ReplayableDomainEvent, TrackDiff,
    UpdatedEntityPair, UseCaseV3,
};
use example_core_entity::{PartyId, ScheduledCancel, ScheduledCancelError};
use thiserror::Error;

const MIN_SCHEDULE_AHEAD_MS: u64 = 5_000;
const MAX_DAILY_TRIGGERS: u8 = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleHyperliquidCancelCmd {
    pub party_id: PartyId,
    /// `None` 清除当前计划，`Some` 设置或替换计划。
    pub cancel_at_ms: Option<u64>,
    pub now_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleHyperliquidCancelState {
    pub scheduled_cancel: ScheduledCancel,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleHyperliquidCancelChanges {
    pub changed_schedule: UpdatedEntityPair<ScheduledCancel>,
    pub replaced_cancel_at_ms: Option<u64>,
    events: Vec<ReplayableDomainEvent>,
}

impl common_entity::ReplayableEntityChanged for ScheduleHyperliquidCancelChanges {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEvent> {
        self.events.iter().collect()
    }
}

impl ScheduleHyperliquidCancelChanges {
    pub fn preallocated(schedule: ScheduledCancel) -> Self {
        let mut event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
        event
            .field_changes
            .reserve(ScheduledCancel::MAX_FIELD_CHANGES);
        Self {
            changed_schedule: UpdatedEntityPair::new(schedule.clone(), schedule),
            replaced_cancel_at_ms: None,
            events: vec![event],
        }
    }
}

impl ReplayableChanges for ScheduleHyperliquidCancelChanges {
    fn to_replayable_events(
        &self,
        metadata: &LogEntryMetadata,
    ) -> Result<Vec<ReplayableDomainEvent>, EntityError> {
        Ok(vec![self.changed_schedule.after.track_update_event_from(
            &self.changed_schedule.before,
            metadata,
        )?])
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ScheduleHyperliquidCancelError {
    #[error(transparent)]
    Entity(#[from] EntityError),
    #[error("scheduled cancel must be at least five seconds in the future")]
    TooSoon,
    #[error("scheduled cancel timestamp overflow")]
    TimestampOverflow,
    #[error("scheduled cancel state belongs to a different user")]
    UserMismatch,
    #[error("daily scheduled cancel trigger limit reached")]
    DailyTriggerLimitReached,
    #[error(transparent)]
    Schedule(#[from] ScheduledCancelError),
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ScheduleHyperliquidCancelUseCase;

impl common_entity::UseCaseV3Kernel for ScheduleHyperliquidCancelUseCase {
    type Command = ScheduleHyperliquidCancelCmd;
    type StateGiven = ScheduleHyperliquidCancelState;
    type Error = ScheduleHyperliquidCancelError;
    type StateChanged = ScheduleHyperliquidCancelChanges;

    fn check_command_unchecked(&self, cmd: &LogEntry<Self::Command>) -> Result<(), Self::Error> {
        if let Some(cancel_at_ms) = cmd.cancel_at_ms {
            let earliest = cmd
                .now_ms
                .checked_add(MIN_SCHEDULE_AHEAD_MS)
                .ok_or(ScheduleHyperliquidCancelError::TimestampOverflow)?;
            if cancel_at_ms < earliest {
                return Err(ScheduleHyperliquidCancelError::TooSoon);
            }
        }
        Ok(())
    }

    fn validate_state_given_unchecked(
        &self,
        cmd: &LogEntry<Self::Command>,
        state: &Self::StateGiven,
    ) -> Result<(), Self::Error> {
        if state.scheduled_cancel.party_id() != &cmd.party_id {
            return Err(ScheduleHyperliquidCancelError::UserMismatch);
        }
        if cmd.cancel_at_ms.is_some()
            && state.scheduled_cancel.trigger_count_at(cmd.now_ms) >= MAX_DAILY_TRIGGERS
        {
            return Err(ScheduleHyperliquidCancelError::DailyTriggerLimitReached);
        }
        Ok(())
    }

    fn compute_state_changed_only_into_unchecked(
        &self,
        cmd: &LogEntry<Self::Command>,
        state: &Self::StateGiven,
        state_changed: &mut Self::StateChanged,
    ) -> Result<(), Self::Error> {
        state_changed
            .changed_schedule
            .before
            .clone_from(&state.scheduled_cancel);
        state_changed
            .changed_schedule
            .after
            .clone_from(&state.scheduled_cancel);
        state_changed.replaced_cancel_at_ms = state_changed
            .changed_schedule
            .after
            .replace(cmd.cancel_at_ms, cmd.now_ms)?;
        state_changed.events[0].field_changes.clear();
        state_changed
            .changed_schedule
            .after
            .track_update_event_from_into(
                &state_changed.changed_schedule.before,
                cmd.metadata(),
                &mut state_changed.events[0],
            )?;
        Ok(())
    }
}
