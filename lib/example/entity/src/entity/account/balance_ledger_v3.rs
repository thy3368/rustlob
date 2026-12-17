use common_entity::{
    AggregateRole, Entity, EntityError, EntityMutationModel, FinancialClassification,
    FourColorArchetype,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::balance_v2::BalanceV2;
use crate::entity::common::PartyId;

const BALANCE_LEDGER_V3_ENTITY_TYPE: u8 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
/// 余额账本记录的生命周期状态。
pub enum BalanceLedgerV3State {
    /// 尚未记录余额变更前后快照。
    Pending,
    /// 已记录完整的余额变更前后快照。
    Applied,
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// 驱动余额账本记录状态迁移的领域事件。
pub enum BalanceLedgerV3Event {
    /// 记录已经由余额实体完成的原子变更。
    ///
    /// `applied_at` 和 `lsn` 为兼容字段；执行迁移时以外层 [`LogEntry`] 的元数据为准。
    BalanceApplied {
        balance_before: BalanceV2,
        balance_after: BalanceV2,
        applied_at: u64,
        lsn: u64,
    },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// 余额账本迁移产生的兼容输出。
pub enum BalanceLedgerV3Output {
    /// 已校验并记录的余额 before/after 快照对。
    Applied {
        balance_before: BalanceV2,
        balance_after: BalanceV2,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
/// 余额账本构造或迁移失败的业务原因。
pub enum BalanceLedgerV3Error {
    #[error("replay projection failed: {0}")]
    Replay(#[from] EntityError),
    #[error("ledger amount must be greater than zero")]
    InvalidAmount,
    #[error("balance identity does not match ledger")]
    BalanceIdentityMismatch,
    #[error("balance snapshots do not use the event lsn")]
    BalanceVersionMismatch,
    #[error("ledger snapshots are incomplete or inconsistent")]
    IncompleteSnapshots,
    #[error("ledger has already been applied")]
    AlreadyApplied,
    #[error("application time moves backwards")]
    TimeWentBackwards,
    #[error("stale lsn {incoming_lsn}; current lsn is {current_lsn}")]
    StaleLsn { incoming_lsn: u64, current_lsn: u64 },
}

/// 一条 create-only 余额账务事实；余额先完成 FSM 迁移，再由本实体校验并记录快照。
///
/// `version` 使用事件携带的全局 command LSN，不是本地自增 revision；它可以跳号，
/// 同一 command 修改余额并生成 ledger 时二者共享同一 LSN。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalanceLedgerV3 {
    pub entry_id: u64,
    pub party_id: PartyId,
    pub account_id: u64,
    pub coin_idx: u64,
    pub amount: Decimal,
    pub before_available: Option<Decimal>,
    pub before_frozen: Option<Decimal>,
    pub after_available: Option<Decimal>,
    pub after_frozen: Option<Decimal>,
    pub created_at: u64,
    pub version: u64,
    pub updated_at: u64,
}

impl BalanceLedgerV3 {
    /// 创建一条等待记录余额快照的账本事实。
    ///
    /// 本实体只记录调用方已经应用完成的余额变更，不负责修改余额。`amount` 必须为正数。
    pub fn new(
        entry_id: u64,
        balance: &BalanceV2,
        amount: Decimal,
        created_at: u64,
    ) -> Result<Self, BalanceLedgerV3Error> {
        if amount <= Decimal::ZERO {
            return Err(BalanceLedgerV3Error::InvalidAmount);
        }
        Ok(Self {
            entry_id,
            party_id: *balance.party_id(),
            account_id: balance.account_id(),
            coin_idx: balance.coin_idx(),
            amount,
            before_available: None,
            before_frozen: None,
            after_available: None,
            after_frozen: None,
            created_at,
            version: 0,
            updated_at: created_at,
        })
    }

    /// 根据四个快照字段判断当前状态；部分快照视为损坏数据。
    pub fn state(&self) -> Result<BalanceLedgerV3State, BalanceLedgerV3Error> {
        match (
            self.before_available,
            self.before_frozen,
            self.after_available,
            self.after_frozen,
        ) {
            (None, None, None, None) => Ok(BalanceLedgerV3State::Pending),
            (Some(_), Some(_), Some(_), Some(_)) => Ok(BalanceLedgerV3State::Applied),
            _ => Err(BalanceLedgerV3Error::IncompleteSnapshots),
        }
    }

    fn matches_balance_identity(&self, balance: &BalanceV2) -> bool {
        balance.party_id() == &self.party_id
            && balance.account_id() == self.account_id
            && balance.coin_idx() == self.coin_idx
    }
}

impl common_entity::fsm_v3::FsmKernel for BalanceLedgerV3 {
    const MAX_FIELD_CHANGES: usize = Self::FIELD_COUNT as usize;
    fn write_changes(
        &self,
        after: &Self,
        event: &mut common_entity::ReplayableDomainEventV7<&common_entity::Bump>,
    ) -> Result<(), common_entity::ReplayErrorV7> {
        after.write_fields(Some(self), event)
    }

    type Command = BalanceLedgerV3Event;
    type Error = BalanceLedgerV3Error;

    /// 校验余额 after 快照采用 envelope LSN、before 快照不晚于该 LSN，再生成完整后态。
    ///
    /// 仅允许 `Pending -> Applied`。所有校验均在 clone 上一次性提交前完成，失败不会改变原实体；
    /// ledger 只记录余额事实，不负责把变更应用到余额实体。
    fn derive_transition_into_unchecked(
        &self,
        metadata: &common_entity::LogEntryMetadata,
        command: Self::Command,
        after: &mut Self,
    ) -> Result<(), Self::Error> {
        let lsn = metadata.lsn();
        let logical_ts = metadata.logical_ts();
        let BalanceLedgerV3Event::BalanceApplied {
            balance_before,
            balance_after,
            ..
        } = command;

        if self.state()? == BalanceLedgerV3State::Applied {
            return Err(BalanceLedgerV3Error::AlreadyApplied);
        }
        if self.amount <= Decimal::ZERO {
            return Err(BalanceLedgerV3Error::InvalidAmount);
        }
        if lsn < self.version {
            return Err(BalanceLedgerV3Error::StaleLsn {
                incoming_lsn: lsn,
                current_lsn: self.version,
            });
        }

        if !self.matches_balance_identity(&balance_before)
            || !self.matches_balance_identity(&balance_after)
        {
            return Err(BalanceLedgerV3Error::BalanceIdentityMismatch);
        }
        if balance_before.position().0 > lsn || balance_after.position().0 != lsn {
            return Err(BalanceLedgerV3Error::BalanceVersionMismatch);
        }
        if logical_ts < self.created_at || balance_after.updated_at() != logical_ts {
            return Err(BalanceLedgerV3Error::TimeWentBackwards);
        }

        after.clone_from(self);
        after.before_available = Some(balance_before.available());
        after.before_frozen = Some(balance_before.frozen());
        after.after_available = Some(balance_after.available());
        after.after_frozen = Some(balance_after.frozen());
        after.version = lsn;
        after.updated_at = logical_ts;
        Ok(())
    }

    fn event_type(_: &Self::Command) -> u8 {
        1
    }
}

impl BalanceLedgerV3 {
    pub const FIELD_COUNT: u16 = 12;
    fn write_fields(
        &self,
        before: Option<&Self>,
        event: &mut common_entity::ReplayableDomainEventV7<&common_entity::Bump>,
    ) -> Result<(), common_entity::ReplayErrorV7> {
        if before.is_none_or(|old| old.entry_id != self.entry_id) {
            event.add_u64(1, before.map(|old| old.entry_id), Some(self.entry_id))?;
        }
        if before.is_none_or(|old| old.party_id != self.party_id) {
            event.add_str(
                2,
                before.map(|old| old.party_id.as_str()),
                Some(self.party_id.as_str()),
            )?;
        }
        if before.is_none_or(|old| old.account_id != self.account_id) {
            event.add_u64(3, before.map(|old| old.account_id), Some(self.account_id))?;
        }
        if before.is_none_or(|old| old.coin_idx != self.coin_idx) {
            event.add_u64(4, before.map(|old| old.coin_idx), Some(self.coin_idx))?;
        }
        if before.is_none_or(|old| old.amount != self.amount) {
            event.add_u128(
                5,
                before.map(|old| u128::from_le_bytes(old.amount.serialize())),
                Some(u128::from_le_bytes(self.amount.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.before_available != self.before_available) {
            event.add_u128(
                6,
                before.and_then(|old| {
                    old.before_available
                        .map(|value| u128::from_le_bytes(value.serialize()))
                }),
                self.before_available
                    .map(|value| u128::from_le_bytes(value.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.before_frozen != self.before_frozen) {
            event.add_u128(
                7,
                before.and_then(|old| {
                    old.before_frozen
                        .map(|value| u128::from_le_bytes(value.serialize()))
                }),
                self.before_frozen
                    .map(|value| u128::from_le_bytes(value.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.after_available != self.after_available) {
            event.add_u128(
                8,
                before.and_then(|old| {
                    old.after_available
                        .map(|value| u128::from_le_bytes(value.serialize()))
                }),
                self.after_available
                    .map(|value| u128::from_le_bytes(value.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.after_frozen != self.after_frozen) {
            event.add_u128(
                9,
                before.and_then(|old| {
                    old.after_frozen
                        .map(|value| u128::from_le_bytes(value.serialize()))
                }),
                self.after_frozen
                    .map(|value| u128::from_le_bytes(value.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.created_at != self.created_at) {
            event.add_u64(10, before.map(|old| old.created_at), Some(self.created_at))?;
        }
        if before.is_none_or(|old| old.version != self.version) {
            event.add_u64(11, before.map(|old| old.version), Some(self.version))?;
        }
        if before.is_none_or(|old| old.updated_at != self.updated_at) {
            event.add_u64(12, before.map(|old| old.updated_at), Some(self.updated_at))?;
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

impl BalanceLedgerV3 {
    pub fn partition(&self) -> u8 {
        (self.account_id % 256) as u8
    }
}

impl Entity for BalanceLedgerV3 {
    fn entity_id(&self) -> u64 {
        self.entry_id
    }
    fn entity_type() -> u8 {
        BALANCE_LEDGER_V3_ENTITY_TYPE
    }
    fn is_derived() -> bool {
        true
    }
    fn four_color_archetype() -> FourColorArchetype {
        FourColorArchetype::MomentInterval
    }
    fn mutation_model() -> EntityMutationModel {
        EntityMutationModel::AppendOnlyRecord
    }
    fn aggregate_role() -> AggregateRole {
        AggregateRole::AggregateRoot
    }
    fn financial_classification() -> FinancialClassification {
        FinancialClassification::LedgerEntry
    }
    fn lsn(&self) -> u64 {
        self.version
    }

    fn owner_id(&self) -> common_entity::PartyId {
        self.party_id
    }

    fn op_id(&self) -> common_entity::PartyId {
        self.owner_id()
    }

    fn created_at(&self) -> u64 {
        self.created_at
    }

    fn updated_at(&self) -> u64 {
        self.updated_at
    }
}

impl From<common_entity::ReplayErrorV7> for BalanceLedgerV3Error {
    fn from(e: common_entity::ReplayErrorV7) -> Self {
        common_entity::EntityError::from(e).into()
    }
}
