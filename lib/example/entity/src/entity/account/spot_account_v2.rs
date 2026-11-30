use common_entity::fsm_v2::Fsm;
use common_entity::{
    AggregateRole, Entity, EntityError, EntityFieldChange, FourColorArchetype, LogEntry,
    ReplayableDomainEvent, Shard, TrackDiff,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

const ACCOUNT_ENTITY_TYPE: u8 = 1;

/// 账户主档生命周期状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccountStatus {
    /// 账户可正常交易和资金操作。
    Active,
    /// 账户被风控冻结，禁止交易和资金操作。
    Frozen,
    /// 账户已关闭的终态。
    Closed,
}

impl AccountStatus {
    /// 返回稳定的小写状态标签，用于 replay 字段序列化。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Frozen => "frozen",
            Self::Closed => "closed",
        }
    }
}

/// 账户生命周期事件；日志位置、逻辑时间与操作者均由 [`LogEntry`] 提供。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpotAccountEvent {
    /// 因风控要求冻结激活账户。
    FreezeForRisk,
    /// 解除风控冻结，使账户恢复激活。
    UnfreezeFromRisk,
}

/// 账户生命周期迁移错误。
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SpotAccountError {
    #[error("replay projection failed: {0}")]
    Replay(#[from] EntityError),
    /// 当前状态不接受指定事件，包括已经关闭的终态。
    #[error("account state {state:?} does not accept event {event:?}")]
    InvalidTransition {
        state: AccountStatus,
        event: SpotAccountEvent,
    },
    /// 事件时间早于账户已有时间事实。
    #[error(
        "event timestamp {timestamp} is earlier than the earliest allowed timestamp {earliest_allowed}"
    )]
    TimestampRegression {
        timestamp: u64,
        earliest_allowed: u64,
    },
    /// command 日志位置没有严格晚于账户已经应用的位置。
    #[error(
        "stale command position ({incoming_lsn}, {incoming_command_index}); current position is ({current_lsn}, {current_command_index})"
    )]
    StalePosition {
        incoming_lsn: u64,
        incoming_command_index: u32,
        current_lsn: u64,
        current_command_index: u32,
    },
}

/// 交易账户主档。
///
/// 这是 `Party/Place/Thing + AggregateRoot + VersionedMutable`，不承载币种余额。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpotAccount {
    replay_events: Vec<ReplayableDomainEvent>,
    account_id: u64,
    party_id: crate::entity::common::PartyId,
    status: AccountStatus,
    operator_id: String,
    lsn: u64,
    command_index: u32,
    created_at: u64,
    updated_at: u64,
}

impl SpotAccount {
    /// 从已经校验过的业务事实或回放快照装配账户主档。
    ///
    /// 初始操作者等于 owner，command index 为 `0`，更新时间等于创建时间。
    pub fn new(
        account_id: u64,
        party_id: crate::entity::common::PartyId,
        status: AccountStatus,
        lsn: u64,
        created_at: u64,
    ) -> Self {
        let operator_id = party_id.to_string();
        Self {
            replay_events: Vec::new(),
            account_id,
            party_id,
            status,
            operator_id,
            lsn,
            command_index: 0,
            created_at,
            updated_at: created_at,
        }
    }

    pub const fn account_id(&self) -> u64 {
        self.account_id
    }
    pub fn party_id(&self) -> &crate::entity::common::PartyId {
        &self.party_id
    }
    pub const fn status(&self) -> AccountStatus {
        self.status
    }
    pub fn operator_id(&self) -> &str {
        &self.operator_id
    }
    pub const fn position(&self) -> (u64, u32) {
        (self.lsn, self.command_index)
    }
    pub const fn created_at(&self) -> u64 {
        self.created_at
    }
    pub const fn updated_at(&self) -> u64 {
        self.updated_at
    }

    /// 返回账户当前是否允许交易和资金操作。
    pub fn allows_trading_and_funding(&self) -> bool {
        self.status == AccountStatus::Active
    }
}

impl Fsm for SpotAccount {
    type Command = SpotAccountEvent;
    type Error = SpotAccountError;

    fn derive_transition(&self, command: LogEntry<Self::Command>) -> Result<Self, Self::Error> {
        let event = *command.payload();
        let next_status = match (self.status, event) {
            (AccountStatus::Active, SpotAccountEvent::FreezeForRisk) => AccountStatus::Frozen,
            (AccountStatus::Frozen, SpotAccountEvent::UnfreezeFromRisk) => AccountStatus::Active,
            (state, event) => return Err(SpotAccountError::InvalidTransition { state, event }),
        };

        let timestamp = command.logical_ts();
        let earliest_allowed = self.created_at.max(self.updated_at);
        if timestamp < earliest_allowed {
            return Err(SpotAccountError::TimestampRegression {
                timestamp,
                earliest_allowed,
            });
        }

        let incoming_position = (command.lsn(), command.command_index());
        let current_position = (self.lsn, self.command_index);
        if incoming_position <= current_position {
            return Err(SpotAccountError::StalePosition {
                incoming_lsn: incoming_position.0,
                incoming_command_index: incoming_position.1,
                current_lsn: current_position.0,
                current_command_index: current_position.1,
            });
        }

        let mut after = self.clone();
        after.status = next_status;
        after.operator_id = command.party_id().to_owned();
        after.lsn = incoming_position.0;
        after.command_index = incoming_position.1;
        after.updated_at = timestamp;
        Ok(after)
    }

    fn event_type(command: &Self::Command) -> u8 {
        match command {
            SpotAccountEvent::FreezeForRisk => 1,
            SpotAccountEvent::UnfreezeFromRisk => 2,
        }
    }
}

impl TrackDiff for SpotAccount {
    fn created_field_changes(&self) -> Vec<EntityFieldChange> {
        vec![
            EntityFieldChange::new("account_id", "", self.account_id.to_string()),
            EntityFieldChange::new("party_id", "", self.party_id.to_string()),
            EntityFieldChange::new("status", "", self.status.as_str()),
            EntityFieldChange::new("operator_id", "", self.operator_id.clone()),
            EntityFieldChange::new("created_at", "", self.created_at.to_string()),
            EntityFieldChange::new("updated_at", "", self.updated_at.to_string()),
        ]
    }

    fn diff(&self, other: &Self) -> Vec<EntityFieldChange> {
        let mut changes = Vec::with_capacity(3);
        if self.status != other.status {
            changes.push(EntityFieldChange::new(
                "status",
                self.status.as_str(),
                other.status.as_str(),
            ));
        }
        if self.operator_id != other.operator_id {
            changes.push(EntityFieldChange::new(
                "operator_id",
                self.operator_id.clone(),
                other.operator_id.clone(),
            ));
        }
        if self.updated_at != other.updated_at {
            changes.push(EntityFieldChange::new(
                "updated_at",
                self.updated_at.to_string(),
                other.updated_at.to_string(),
            ));
        }
        changes
    }
}

impl Shard for SpotAccount {
    fn partition(&self) -> u8 {
        (common_entity::stable_string_entity_id(self.party_id.as_ref()) % 256) as u8
    }
}

impl Entity for SpotAccount {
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
        self.account_id
    }
    fn owner_id(&self) -> String {
        self.party_id.to_string()
    }
    fn op_id(&self) -> String {
        self.operator_id.clone()
    }
    fn lsn(&self) -> u64 {
        self.lsn
    }
    fn command_index(&self) -> u32 {
        self.command_index
    }
    fn created_at(&self) -> u64 {
        self.created_at
    }
    fn updated_at(&self) -> u64 {
        self.updated_at
    }
    fn is_derived() -> bool {
        false
    }
    fn entity_type() -> u8 {
        ACCOUNT_ENTITY_TYPE
    }
    fn four_color_archetype() -> FourColorArchetype {
        FourColorArchetype::PartyPlaceThing
    }
    fn aggregate_role() -> AggregateRole {
        AggregateRole::AggregateRoot
    }
    fn replay_field_type(field_name: &str) -> u8 {
        match field_name {
            "account_id" | "party_id" | "operator_id" | "created_at" | "updated_at" => 1,
            _ => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use common_entity::{LogEntrySequencer, ReplayEventMetadata};

    use super::*;

    const TOPIC: u8 = 7;
    const PARTITION: u8 = 9;
    const CREATED_AT: u64 = 100;

    fn account(status: AccountStatus) -> SpotAccount {
        SpotAccount::new(42, "owner".into(), status, 10, CREATED_AT)
    }

    fn command(
        lsn: u64,
        index: u32,
        ts: u64,
        operator: &str,
        event: SpotAccountEvent,
    ) -> LogEntry<SpotAccountEvent> {
        LogEntrySequencer::from_metadata_with_topic_at(
            TOPIC,
            PARTITION,
            lsn,
            index,
            ts,
            1,
            2,
            operator.to_owned(),
            event,
        )
    }

    fn change<'a>(
        event: &'a ReplayableDomainEvent,
        name: &str,
    ) -> &'a common_entity::ReplayFieldChange {
        event
            .field_changes
            .iter()
            .find(|item| item.field_name_as_str() == Ok(name))
            .unwrap()
    }

    #[test]
    fn constructor_queries_and_classification_are_complete() {
        let subject = account(AccountStatus::Active);
        assert_eq!(subject.account_id(), 42);
        assert_eq!(subject.party_id().as_ref(), "owner");
        assert_eq!(subject.status(), AccountStatus::Active);
        assert_eq!(subject.operator_id(), "owner");
        assert_eq!(subject.position(), (10, 0));
        assert_eq!((subject.created_at(), subject.updated_at()), (100, 100));
        assert!(subject.allows_trading_and_funding());
        assert_eq!(
            (subject.owner_id(), subject.op_id()),
            ("owner".into(), "owner".into())
        );
        assert_eq!(
            SpotAccount::four_color_archetype(),
            FourColorArchetype::PartyPlaceThing
        );
        assert_eq!(SpotAccount::aggregate_role(), AggregateRole::AggregateRoot);
    }

    #[test]
    fn freeze_then_same_lsn_later_command_unfreezes_and_updates_audit_facts() {
        let frozen = account(AccountStatus::Active)
            .transition(command(11, 0, 110, "risk", SpotAccountEvent::FreezeForRisk))
            .unwrap();
        assert_eq!(
            (frozen.status(), frozen.operator_id(), frozen.position()),
            (AccountStatus::Frozen, "risk", (11, 0))
        );
        assert_eq!(frozen.owner_id(), "owner");
        assert!(!frozen.allows_trading_and_funding());

        let active = frozen
            .transition(command(
                11,
                1,
                111,
                "supervisor",
                SpotAccountEvent::UnfreezeFromRisk,
            ))
            .unwrap();
        assert_eq!(
            (active.status(), active.operator_id(), active.position()),
            (AccountStatus::Active, "supervisor", (11, 1))
        );
        assert_eq!(active.updated_at(), 111);
    }

    #[test]
    fn complete_invalid_matrix_including_closed_terminal_is_atomic() {
        for (status, event) in [
            (AccountStatus::Active, SpotAccountEvent::UnfreezeFromRisk),
            (AccountStatus::Frozen, SpotAccountEvent::FreezeForRisk),
            (AccountStatus::Closed, SpotAccountEvent::FreezeForRisk),
            (AccountStatus::Closed, SpotAccountEvent::UnfreezeFromRisk),
        ] {
            let subject = account(status);
            let before = subject.clone();
            assert_eq!(
                subject.transition(command(11, 0, 110, "risk", event)),
                Err(SpotAccountError::InvalidTransition {
                    state: status,
                    event
                })
            );
            assert_eq!(subject, before);
        }
    }

    #[test]
    fn regressed_time_and_stale_positions_are_atomic() {
        let subject = account(AccountStatus::Active);
        let before = subject.clone();
        assert_eq!(
            subject.transition(command(11, 0, 99, "risk", SpotAccountEvent::FreezeForRisk)),
            Err(SpotAccountError::TimestampRegression {
                timestamp: 99,
                earliest_allowed: 100
            })
        );
        assert_eq!(subject, before);

        for (lsn, index) in [(9, 99), (10, 0)] {
            let subject = account(AccountStatus::Active);
            let before = subject.clone();
            assert_eq!(
                subject.transition(command(
                    lsn,
                    index,
                    110,
                    "risk",
                    SpotAccountEvent::FreezeForRisk
                )),
                Err(SpotAccountError::StalePosition {
                    incoming_lsn: lsn,
                    incoming_command_index: index,
                    current_lsn: 10,
                    current_command_index: 0,
                })
            );
            assert_eq!(subject, before);
        }
    }

    #[test]
    fn update_replay_event_carries_envelope_predecessor_and_field_diff() {
        let after = account(AccountStatus::Active)
            .transition(command(10, 1, 120, "risk", SpotAccountEvent::FreezeForRisk))
            .unwrap();
        let event = after.replay_events().last().unwrap();
        assert_eq!((event.t, event.p), (TOPIC, PARTITION));
        assert_eq!((event.lsn, event.command_index), (10, 1));
        assert_eq!((event.previous_lsn, event.previous_command_index), (10, 0));
        assert_eq!((event.domain_event_type, event.logical_ts), (1, 120));
        assert_eq!(event.field_changes.len(), 3);
        assert_eq!(change(event, "status").old_value_bytes(), b"active");
        assert_eq!(change(event, "status").new_value_bytes(), b"frozen");
        assert_eq!(change(event, "operator_id").new_value_bytes(), b"risk");
        assert_eq!(change(event, "updated_at").new_value_bytes(), b"120");
    }

    #[test]
    fn create_projection_contains_identity_owner_status_operator_and_times() {
        let event = account(AccountStatus::Frozen)
            .track_create_event(ReplayEventMetadata::new(3, 4, 10, 0, CREATED_AT))
            .unwrap();
        let names: Vec<_> = event
            .field_changes
            .iter()
            .map(|item| item.field_name_as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "account_id",
                "party_id",
                "status",
                "operator_id",
                "created_at",
                "updated_at",
            ]
        );
    }
}
