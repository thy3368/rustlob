use common_entity::fsm_v2::Fsm;
use common_entity::{
    AggregateRole, Entity, EntityError, EntityFieldChange, EntityMutationModel,
    FinancialClassification, FourColorArchetype, LogAttr, LogEntry, ReplayEventMetadata,
    ReplayableDomainEvent, Shard, TrackDiff, UpdatedEntityPair,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::balance_v2::BalanceV2;
use crate::entity::common::PartyId;

const BALANCE_LEDGER_V3_ENTITY_TYPE: u8 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BalanceLedgerV3State {
    Pending,
    Applied,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BalanceLedgerV3Event {
    BalanceApplied {
        balance_update: UpdatedEntityPair<BalanceV2>,
        applied_at: u64,
        lsn: u64,
    },
}
impl Shard for BalanceLedgerV3Event {
    fn partition(&self) -> u8 {
        0
    }
}
impl LogAttr for BalanceLedgerV3Event {
    fn lsn(&self) -> u64 {
        let Self::BalanceApplied { lsn, .. } = self;
        *lsn
    }
    fn logical_ts(&self) -> u64 {
        let Self::BalanceApplied { applied_at, .. } = self;
        *applied_at
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BalanceLedgerV3Output {
    Applied {
        balance_update: UpdatedEntityPair<BalanceV2>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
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
}

impl BalanceLedgerV3 {
    /// 校验余额 after 快照采用事件 LSN，before 快照不晚于事件 LSN，然后原子记录快照。
    fn transition_working(
        &mut self,
        metadata: ReplayEventMetadata,
        event: BalanceLedgerV3Event,
    ) -> Result<(BalanceLedgerV3State, BalanceLedgerV3Output), BalanceLedgerV3Error> {
        if self.state()? == BalanceLedgerV3State::Applied {
            return Err(BalanceLedgerV3Error::AlreadyApplied);
        }
        if self.amount <= Decimal::ZERO {
            return Err(BalanceLedgerV3Error::InvalidAmount);
        }

        let BalanceLedgerV3Event::BalanceApplied {
            balance_update,
            applied_at: _,
            lsn: _,
        } = event;
        let applied_at = metadata.logical_ts;
        let lsn = metadata.lsn;
        if lsn < self.version {
            return Err(BalanceLedgerV3Error::StaleLsn {
                incoming_lsn: lsn,
                current_lsn: self.version,
            });
        }
        let before = &balance_update.before;
        let after = &balance_update.after;
        if before.party_id() != &self.party_id
            || after.party_id() != &self.party_id
            || before.account_id() != self.account_id
            || after.account_id() != self.account_id
            || before.coin_idx() != self.coin_idx
            || after.coin_idx() != self.coin_idx
        {
            return Err(BalanceLedgerV3Error::BalanceIdentityMismatch);
        }
        if before.position().0 > lsn || after.position().0 != lsn {
            return Err(BalanceLedgerV3Error::BalanceVersionMismatch);
        }
        if applied_at < self.created_at || after.updated_at() != applied_at {
            return Err(BalanceLedgerV3Error::TimeWentBackwards);
        }

        let before_available = before.available();
        let before_frozen = before.frozen();
        let after_available = after.available();
        let after_frozen = after.frozen();

        self.before_available = Some(before_available);
        self.before_frozen = Some(before_frozen);
        self.after_available = Some(after_available);
        self.after_frozen = Some(after_frozen);
        self.version = lsn;
        self.updated_at = applied_at;

        Ok((
            BalanceLedgerV3State::Applied,
            BalanceLedgerV3Output::Applied { balance_update },
        ))
    }
}

impl Fsm for BalanceLedgerV3 {
    type Command = BalanceLedgerV3Event;
    type Error = BalanceLedgerV3Error;

    fn derive_transition(&self, command: LogEntry<Self::Command>) -> Result<Self, Self::Error> {
        let metadata = ReplayEventMetadata::from_log_attr(&command);
        let event = command.into_payload();
        let mut after = self.clone();
        after.transition_working(metadata, event)?;
        Ok(after)
    }

    fn event_type(command: &Self::Command) -> u8 {
        1
    }
}

impl TrackDiff for BalanceLedgerV3 {
    fn created_field_changes(&self) -> Vec<EntityFieldChange> {
        let value = |v: Option<Decimal>| v.map(|n| n.to_string()).unwrap_or_default();
        vec![
            EntityFieldChange::new("entry_id", "", self.entry_id.to_string()),
            EntityFieldChange::new("party_id", "", self.party_id.to_string()),
            EntityFieldChange::new("account_id", "", self.account_id.to_string()),
            EntityFieldChange::new("coin_idx", "", self.coin_idx.to_string()),
            EntityFieldChange::new("amount", "", self.amount.to_string()),
            EntityFieldChange::new("before_available", "", value(self.before_available)),
            EntityFieldChange::new("before_frozen", "", value(self.before_frozen)),
            EntityFieldChange::new("after_available", "", value(self.after_available)),
            EntityFieldChange::new("after_frozen", "", value(self.after_frozen)),
            EntityFieldChange::new("created_at", "", self.created_at.to_string()),
            EntityFieldChange::new("updated_at", "", self.updated_at.to_string()),
        ]
    }
    fn diff(&self, other: &Self) -> Vec<EntityFieldChange> {
        let value = |v: Option<Decimal>| v.map(|n| n.to_string()).unwrap_or_default();
        [
            (
                "before_available",
                value(self.before_available),
                value(other.before_available),
            ),
            (
                "before_frozen",
                value(self.before_frozen),
                value(other.before_frozen),
            ),
            (
                "after_available",
                value(self.after_available),
                value(other.after_available),
            ),
            (
                "after_frozen",
                value(self.after_frozen),
                value(other.after_frozen),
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
}

impl common_entity::Shard for BalanceLedgerV3 {
    fn partition(&self) -> u8 {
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
        todo!()
    }

    fn op_id(&self) -> String {
        todo!()
    }

    fn created_at(&self) -> u64 {
        todo!()
    }

    fn updated_at(&self) -> u64 {
        todo!()
    }
}
