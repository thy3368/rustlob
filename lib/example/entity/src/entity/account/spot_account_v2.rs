use common_entity::fsm_v2::Fsm;
use common_entity::{
    AggregateRole, Entity, EntityError, EntityFieldChange, FourColorArchetype,
    ReplayableDomainEvent, TrackDiff,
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

    fn derive_transition_into(
        &self,
        metadata: &common_entity::LogEntryMetadata,
        event: Self::Command,
        after: &mut Self,
    ) -> Result<(), Self::Error> {
        let next_status = match (self.status, event) {
            (AccountStatus::Active, SpotAccountEvent::FreezeForRisk) => AccountStatus::Frozen,
            (AccountStatus::Frozen, SpotAccountEvent::UnfreezeFromRisk) => AccountStatus::Active,
            (state, event) => return Err(SpotAccountError::InvalidTransition { state, event }),
        };

        let timestamp = metadata.logical_ts();
        let earliest_allowed = self.created_at.max(self.updated_at);
        if timestamp < earliest_allowed {
            return Err(SpotAccountError::TimestampRegression {
                timestamp,
                earliest_allowed,
            });
        }

        let incoming_position = (metadata.lsn(), metadata.command_index());
        let current_position = (self.lsn, self.command_index);
        if incoming_position <= current_position {
            return Err(SpotAccountError::StalePosition {
                incoming_lsn: incoming_position.0,
                incoming_command_index: incoming_position.1,
                current_lsn: current_position.0,
                current_command_index: current_position.1,
            });
        }

        after.clone_from(self);
        after.status = next_status;
        after.operator_id = metadata.party_id().to_owned();
        after.lsn = incoming_position.0;
        after.command_index = incoming_position.1;
        after.updated_at = timestamp;
        Ok(())
    }

    fn event_type(command: &Self::Command) -> u8 {
        match command {
            SpotAccountEvent::FreezeForRisk => 1,
            SpotAccountEvent::UnfreezeFromRisk => 2,
        }
    }
}

impl TrackDiff for SpotAccount {
    const MAX_FIELD_CHANGES: usize = 3;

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
    fn track_update_event_from_into(
        &self,
        old: &Self,
        metadata: &common_entity::LogEntryMetadata,
        event: &mut common_entity::ReplayableDomainEvent,
    ) -> Result<(), common_entity::EntityError> {
        common_entity::prepare_update_event(self, old, metadata, event)?;
        let changes = &mut event.field_changes;
        common_entity::push_replay_display_change(
            changes,
            "status",
            &old.status.as_str(),
            &self.status.as_str(),
            0,
        );
        common_entity::push_replay_display_change(
            changes,
            "operator_id",
            &old.operator_id,
            &self.operator_id,
            0,
        );
        common_entity::push_replay_display_change(
            changes,
            "updated_at",
            &old.updated_at,
            &self.updated_at,
            1,
        );
        common_entity::finish_update_event::<Self>(event)
    }
}

impl SpotAccount {
    pub fn partition(&self) -> u8 {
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
    fn reserve_replay_events(&mut self, additional: usize) {
        self.replay_events.reserve(additional);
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
