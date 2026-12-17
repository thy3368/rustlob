use common_entity::{AggregateRole, Entity, EntityError, FourColorArchetype, PartyId};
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
#[derive(Debug, Clone, PartialEq, Eq)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpotAccount {
    account_id: u64,
    party_id: PartyId,
    status: AccountStatus,
    operator_id: PartyId,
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
        party_id: PartyId,
        status: AccountStatus,
        lsn: u64,
        created_at: u64,
    ) -> Self {
        let operator_id = party_id;
        Self {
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
        self.operator_id.as_str()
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

impl common_entity::fsm_v3::FsmKernel for SpotAccount {
    const MAX_FIELD_CHANGES: usize = Self::FIELD_COUNT as usize;
    fn write_changes(
        &self,
        after: &Self,
        event: &mut common_entity::ReplayableDomainEventV7<&common_entity::Bump>,
    ) -> Result<(), common_entity::ReplayErrorV7> {
        after.write_fields(Some(self), event)
    }

    type Command = SpotAccountEvent;
    type Error = SpotAccountError;

    fn derive_transition_into_unchecked(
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
        after.operator_id = metadata.party_id_value();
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

impl SpotAccount {
    pub const FIELD_COUNT: u16 = 6;
    fn write_fields(
        &self,
        before: Option<&Self>,
        event: &mut common_entity::ReplayableDomainEventV7<&common_entity::Bump>,
    ) -> Result<(), common_entity::ReplayErrorV7> {
        if before.is_none_or(|old| old.account_id != self.account_id) {
            event.add_u64(1, before.map(|old| old.account_id), Some(self.account_id))?;
        }
        if before.is_none_or(|old| old.party_id != self.party_id) {
            event.add_str(
                2,
                before.map(|old| old.party_id.as_str()),
                Some(self.party_id.as_str()),
            )?;
        }
        if before.is_none_or(|old| old.status != self.status) {
            event.add_u32(
                3,
                before.map(|old| old.status as u32),
                Some(self.status as u32),
            )?;
        }
        if before.is_none_or(|old| old.operator_id != self.operator_id) {
            event.add_str(
                4,
                before.map(|old| old.operator_id.as_str()),
                Some(self.operator_id.as_str()),
            )?;
        }
        if before.is_none_or(|old| old.created_at != self.created_at) {
            event.add_u64(5, before.map(|old| old.created_at), Some(self.created_at))?;
        }
        if before.is_none_or(|old| old.updated_at != self.updated_at) {
            event.add_u64(6, before.map(|old| old.updated_at), Some(self.updated_at))?;
        }

        Ok(())
    }
    pub fn create_event<'a>(
        &self,
        arena: &'a common_entity::Bump,
        metadata: &common_entity::LogEntryMetadata,
    ) -> Result<
        common_entity::ReplayableDomainEventV7<&'a common_entity::Bump>,
        common_entity::EntityError,
    > {
        let mut event = common_entity::ReplayableDomainEventV7::slot(arena, Self::FIELD_COUNT);
        event.reset_header(self, metadata, common_entity::EntityChangeTypeV7::Created);
        self.write_fields(None, &mut event)?;
        Ok(event)
    }
    pub fn write_update(
        &self,
        before: &Self,
        metadata: &common_entity::LogEntryMetadata,
        event: &mut common_entity::ReplayableDomainEventV7<&common_entity::Bump>,
    ) -> Result<(), common_entity::EntityError> {
        if common_entity::Entity::entity_id(self) != common_entity::Entity::entity_id(before) {
            return Err(common_entity::EntityError::Static("entity ID mismatch"));
        }
        event.reset_header(before, metadata, common_entity::EntityChangeTypeV7::Updated);
        self.write_fields(Some(before), event)?;
        if event.field_change_count() == 0 {
            return Err(common_entity::EntityError::NoChangesDetected);
        }
        Ok(())
    }
    pub fn update_event<'a>(
        &self,
        arena: &'a common_entity::Bump,
        before: &Self,
        metadata: &common_entity::LogEntryMetadata,
    ) -> Result<
        common_entity::ReplayableDomainEventV7<&'a common_entity::Bump>,
        common_entity::EntityError,
    > {
        let mut event = common_entity::ReplayableDomainEventV7::slot(arena, Self::FIELD_COUNT);
        self.write_update(before, metadata, &mut event)?;
        Ok(event)
    }
}

impl SpotAccount {
    pub fn partition(&self) -> u8 {
        (common_entity::stable_string_entity_id(self.party_id.as_ref()) % 256) as u8
    }
}

impl Entity for SpotAccount {
    fn entity_id(&self) -> u64 {
        self.account_id
    }
    fn owner_id(&self) -> common_entity::PartyId {
        self.party_id
    }
    fn op_id(&self) -> common_entity::PartyId {
        self.operator_id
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
}

impl From<common_entity::ReplayErrorV7> for SpotAccountError {
    fn from(e: common_entity::ReplayErrorV7) -> Self {
        common_entity::EntityError::from(e).into()
    }
}
