pub use entity_derive::{ActionType, ObjectType, action_type, function};

mod cloid;
pub use cloid::{Cloid, CloidError};

/// 在编译期拒绝带有 drop glue 的类型。
#[macro_export]
macro_rules! assert_no_drop {
    ($ty:ty) => {
        const _: () = {
            assert!(!::core::mem::needs_drop::<$ty>());
        };
    };
}

mod entity_v2;
pub use entity_v2::fsm_v2;
mod stable_id;
pub use stable_id::{stable_formatted_entity_id, stable_string_entity_id};

mod sequence;
mod use_case;

pub mod harness;

pub use entity_v2::entity::{
    AggregateRole, Entity, EntityMutationModel, FinancialClassification, FourColorArchetype,
    TrackDiff, finish_update_event, prepare_update_event, project_update_event_from_diff,
    push_replay_debug_change, push_replay_display_change,
};
pub use entity_v2::entity_replayable_event::{
    EntityChangeType, EntityFieldChange, ReplayEventFieldParseError, ReplayFieldChange,
    ReplayableDomainEvent,
};
pub use entity_v2::entity_replayable_event_v2::{
    EntityChangeTypeV2, ReplayEventFieldParseErrorV2, ReplayFieldChangeV2, ReplayableDomainEventV2,
};
pub use entity_v2::entity_replayable_event_v3::*;
pub use entity_v2::entity_replayable_event_v4::*;
pub use entity_v2::entity_replayable_event_v5::*;
pub use entity_v2::read_model::{DomainReadSnapshot, ReadModel};
pub use sequence::id_generator::EntityIdGenerator;
pub use sequence::log_entry_sequencer::{LogEntrySequenceError, LogEntrySequencer, SYSTEM_USER_ID};
pub use sequence::log_entry_sequencer_repo::LogEntrySequencerRepo;
pub use sequence::single_thread_sequencer::{SequenceExhausted, SingleThreadSequencer};
pub use use_case::entity_changes_v3::{
    CreatedEntityEvent, ReplayableEntityChanged, UpdatedEntityEvents,
};
pub use use_case::event_handler::EntityReplayableEventHandler;
pub use use_case::executor_v3::{
    ExecutionErrorV3, StateSinkV3, StateSourceV3, UseCaseContractError, execute_use_case_v3,
};
pub use use_case::function::{
    ComputeView, Function, FunctionExecutor, QueryExecutionError, ReadModelSource,
};
pub use use_case::log_entry::{LogEntry, LogEntryMetadata, PartyId, PartyIdError};
pub use use_case::log_entry_repo::LogEntryRepo;
pub use use_case::request_2_command::Request2Command;
pub use use_case::rewal_log_entry_repo::{RewalLogEntryRepo, RewalLogEntryRepoError};
pub use use_case::use_case_v3::{UseCaseV3, UseCaseV3Kernel};

/// Error raised while tracking entity state into replayable events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntityError {
    EntityIdMismatch {
        expected: String,
        actual: String,
    },
    EntityIdParseError {
        entity_id: String,
        reason: String,
    },
    FieldParseError {
        field: String,
        reason: String,
    },
    NoChangesDetected,
    BufferExhausted,
    CapacityOverflow,
    InvalidEventType,
    /// 业务拒绝使用静态消息，避免在迁移期间分配字符串。
    Static(&'static str),
    Custom(String),
}

impl std::fmt::Display for EntityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EntityIdMismatch { expected, actual } => {
                write!(
                    f,
                    "Entity ID mismatch: expected {}, got {}",
                    expected, actual
                )
            }
            Self::EntityIdParseError { entity_id, reason } => {
                write!(f, "Failed to parse entity ID '{}': {}", entity_id, reason)
            }
            Self::FieldParseError { field, reason } => {
                write!(f, "Failed to parse field '{}': {}", field, reason)
            }
            Self::NoChangesDetected => write!(f, "No changes detected"),
            Self::BufferExhausted => write!(f, "preallocated buffer exhausted"),
            Self::CapacityOverflow => write!(f, "preallocated buffer length overflow"),
            Self::InvalidEventType => write!(f, "FSM event type must be non-zero"),
            Self::Static(message) => f.write_str(message),
            Self::Custom(message) => write!(f, "{}", message),
        }
    }
}

impl std::error::Error for EntityError {}

impl From<String> for EntityError {
    fn from(value: String) -> Self {
        Self::Custom(value)
    }
}

impl From<&str> for EntityError {
    fn from(value: &str) -> Self {
        Self::Custom(value.to_string())
    }
}
