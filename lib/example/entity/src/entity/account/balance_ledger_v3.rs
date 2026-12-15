use common_entity::fsm_v2::Fsm;
use common_entity::{
    AggregateRole, Entity, EntityError, EntityFieldChange, EntityMutationModel,
    FinancialClassification, FourColorArchetype, ReplayableDomainEvent, TrackDiff,
    UpdatedEntityPair,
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
        balance_update: UpdatedEntityPair<BalanceV2>,
        applied_at: u64,
        lsn: u64,
    },
}
#[derive(Debug, Clone, PartialEq, Eq)]
/// 余额账本迁移产生的兼容输出。
pub enum BalanceLedgerV3Output {
    /// 已校验并记录的余额 before/after 快照对。
    Applied {
        balance_update: UpdatedEntityPair<BalanceV2>,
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalanceLedgerV3 {
    replay_events: Vec<ReplayableDomainEvent>,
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
            replay_events: Vec::new(),
            entry_id,
            party_id: balance.party_id().clone(),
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

fn replay_decimal(value: Option<Decimal>) -> String {
    value.map_or_else(String::new, |number| number.to_string())
}

impl Fsm for BalanceLedgerV3 {
    type Command = BalanceLedgerV3Event;
    type Error = BalanceLedgerV3Error;

    /// 校验余额 after 快照采用 envelope LSN、before 快照不晚于该 LSN，再生成完整后态。
    ///
    /// 仅允许 `Pending -> Applied`。所有校验均在 clone 上一次性提交前完成，失败不会改变原实体；
    /// ledger 只记录余额事实，不负责把变更应用到余额实体。
    fn derive_transition_into(
        &self,
        metadata: &common_entity::LogEntryMetadata,
        command: Self::Command,
        after: &mut Self,
    ) -> Result<(), Self::Error> {
        let lsn = metadata.lsn();
        let logical_ts = metadata.logical_ts();
        let BalanceLedgerV3Event::BalanceApplied { balance_update, .. } = command;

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

        let before = &balance_update.before;
        let balance_after = &balance_update.after;
        if !self.matches_balance_identity(before) || !self.matches_balance_identity(balance_after) {
            return Err(BalanceLedgerV3Error::BalanceIdentityMismatch);
        }
        if before.position().0 > lsn || balance_after.position().0 != lsn {
            return Err(BalanceLedgerV3Error::BalanceVersionMismatch);
        }
        if logical_ts < self.created_at || balance_after.updated_at() != logical_ts {
            return Err(BalanceLedgerV3Error::TimeWentBackwards);
        }

        after.clone_from(self);
        after.before_available = Some(before.available());
        after.before_frozen = Some(before.frozen());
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

impl TrackDiff for BalanceLedgerV3 {
    const MAX_FIELD_CHANGES: usize = 5;

    fn created_field_changes(&self) -> Vec<EntityFieldChange> {
        vec![
            EntityFieldChange::new("entry_id", "", self.entry_id.to_string()),
            EntityFieldChange::new("party_id", "", self.party_id.to_string()),
            EntityFieldChange::new("account_id", "", self.account_id.to_string()),
            EntityFieldChange::new("coin_idx", "", self.coin_idx.to_string()),
            EntityFieldChange::new("amount", "", self.amount.to_string()),
            EntityFieldChange::new(
                "before_available",
                "",
                replay_decimal(self.before_available),
            ),
            EntityFieldChange::new("before_frozen", "", replay_decimal(self.before_frozen)),
            EntityFieldChange::new("after_available", "", replay_decimal(self.after_available)),
            EntityFieldChange::new("after_frozen", "", replay_decimal(self.after_frozen)),
            EntityFieldChange::new("created_at", "", self.created_at.to_string()),
            EntityFieldChange::new("updated_at", "", self.updated_at.to_string()),
        ]
    }
    fn diff(&self, other: &Self) -> Vec<EntityFieldChange> {
        [
            (
                "before_available",
                replay_decimal(self.before_available),
                replay_decimal(other.before_available),
            ),
            (
                "before_frozen",
                replay_decimal(self.before_frozen),
                replay_decimal(other.before_frozen),
            ),
            (
                "after_available",
                replay_decimal(self.after_available),
                replay_decimal(other.after_available),
            ),
            (
                "after_frozen",
                replay_decimal(self.after_frozen),
                replay_decimal(other.after_frozen),
            ),
            (
                "updated_at",
                self.updated_at.to_string(),
                other.updated_at.to_string(),
            ),
        ]
        .into_iter()
        .filter(|(_, before, after)| before != after)
        .map(|(name, before, after)| EntityFieldChange::new(name, before, after))
        .collect()
    }
    fn track_update_event_from_into(
        &self,
        old: &Self,
        metadata: &common_entity::LogEntryMetadata,
        event: &mut common_entity::ReplayableDomainEvent,
    ) -> Result<(), common_entity::EntityError> {
        common_entity::prepare_update_event(self, old, metadata, event)?;
        let changes = &mut event.field_changes;
        common_entity::push_replay_debug_change(
            changes,
            "before_available",
            &old.before_available,
            &self.before_available,
            0,
        );
        common_entity::push_replay_debug_change(
            changes,
            "before_frozen",
            &old.before_frozen,
            &self.before_frozen,
            0,
        );
        common_entity::push_replay_debug_change(
            changes,
            "after_available",
            &old.after_available,
            &self.after_available,
            0,
        );
        common_entity::push_replay_debug_change(
            changes,
            "after_frozen",
            &old.after_frozen,
            &self.after_frozen,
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

impl BalanceLedgerV3 {
    pub fn partition(&self) -> u8 {
        (self.account_id % 256) as u8
    }
}

impl Entity for BalanceLedgerV3 {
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
    fn replay_field_type(field_name: &str) -> u8 {
        match field_name {
            "amount" | "before_available" | "before_frozen" | "after_available"
            | "after_frozen" => 1,
            _ => 0,
        }
    }

    fn owner_id(&self) -> String {
        self.party_id.to_string()
    }

    fn op_id(&self) -> String {
        self.party_id.to_string()
    }

    fn created_at(&self) -> u64 {
        self.created_at
    }

    fn updated_at(&self) -> u64 {
        self.updated_at
    }
}
