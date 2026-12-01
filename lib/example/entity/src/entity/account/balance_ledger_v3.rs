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
    fn derive_transition(&self, command: LogEntry<Self::Command>) -> Result<Self, Self::Error> {
        let metadata = ReplayEventMetadata::from_log_attr(&command);
        let BalanceLedgerV3Event::BalanceApplied { balance_update, .. } = command.into_payload();

        if self.state()? == BalanceLedgerV3State::Applied {
            return Err(BalanceLedgerV3Error::AlreadyApplied);
        }
        if self.amount <= Decimal::ZERO {
            return Err(BalanceLedgerV3Error::InvalidAmount);
        }
        if metadata.lsn < self.version {
            return Err(BalanceLedgerV3Error::StaleLsn {
                incoming_lsn: metadata.lsn,
                current_lsn: self.version,
            });
        }

        let before = &balance_update.before;
        let balance_after = &balance_update.after;
        if !self.matches_balance_identity(before) || !self.matches_balance_identity(balance_after) {
            return Err(BalanceLedgerV3Error::BalanceIdentityMismatch);
        }
        if before.position().0 > metadata.lsn || balance_after.position().0 != metadata.lsn {
            return Err(BalanceLedgerV3Error::BalanceVersionMismatch);
        }
        if metadata.logical_ts < self.created_at
            || balance_after.updated_at() != metadata.logical_ts
        {
            return Err(BalanceLedgerV3Error::TimeWentBackwards);
        }

        let mut after = self.clone();
        after.before_available = Some(before.available());
        after.before_frozen = Some(before.frozen());
        after.after_available = Some(balance_after.available());
        after.after_frozen = Some(balance_after.frozen());
        after.version = metadata.lsn;
        after.updated_at = metadata.logical_ts;
        Ok(after)
    }

    fn event_type(_: &Self::Command) -> u8 {
        1
    }
}

impl TrackDiff for BalanceLedgerV3 {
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

#[cfg(test)]
mod tests {
    use common_entity::fsm_v2::Fsm;
    use common_entity::{
        AggregateRole, Entity, EntityMutationModel, FinancialClassification, FourColorArchetype,
        LogEntry, LogEntrySequencer, Shard, TrackDiff, UpdatedEntityPair,
    };
    use rust_decimal::Decimal;

    use super::{
        BALANCE_LEDGER_V3_ENTITY_TYPE, BalanceLedgerV3, BalanceLedgerV3Error, BalanceLedgerV3Event,
        BalanceLedgerV3State,
    };
    use crate::entity::account::balance_v2::{BalanceV2, BalanceV2Command};
    use crate::entity::common::PartyId;

    const CREATED_AT: u64 = 100;
    const APPLIED_AT: u64 = 200;
    const LSN: u64 = 8;

    fn balance(party_id: &str, account_id: u64, coin_idx: u64) -> BalanceV2 {
        BalanceV2::new(
            PartyId::from(party_id),
            account_id,
            coin_idx,
            Decimal::from(10),
            Decimal::from(3),
            3,
            CREATED_AT,
        )
    }

    fn balance_update() -> UpdatedEntityPair<BalanceV2> {
        let before = balance("party-1", 513, 7);
        let after = before
            .transition(LogEntrySequencer::from_metadata(
                LSN,
                APPLIED_AT,
                1,
                2,
                "party-1".to_owned(),
                BalanceV2Command::CreditAvailable {
                    amount: Decimal::from(2),
                },
            ))
            .unwrap();
        UpdatedEntityPair::new(before, after)
    }

    fn ledger() -> BalanceLedgerV3 {
        BalanceLedgerV3::new(
            42,
            &balance("party-1", 513, 7),
            Decimal::from(2),
            CREATED_AT,
        )
        .unwrap()
    }

    fn command_with(
        update: UpdatedEntityPair<BalanceV2>,
        lsn: u64,
        logical_ts: u64,
    ) -> LogEntry<BalanceLedgerV3Event> {
        LogEntrySequencer::from_metadata_with_topic(
            9,
            17,
            lsn,
            logical_ts,
            1,
            2,
            "party-1".to_owned(),
            BalanceLedgerV3Event::BalanceApplied {
                balance_update: update,
                // 故意与 envelope 不同，证明重复字段不形成第二套时序规则。
                applied_at: 1,
                lsn: 1,
            },
        )
    }

    fn command() -> LogEntry<BalanceLedgerV3Event> {
        command_with(balance_update(), LSN, APPLIED_AT)
    }

    #[test]
    fn constructor_accepts_only_positive_amount() {
        let source = balance("party-1", 513, 7);
        assert!(BalanceLedgerV3::new(42, &source, Decimal::ONE, CREATED_AT).is_ok());
        for amount in [Decimal::ZERO, Decimal::NEGATIVE_ONE] {
            assert_eq!(
                BalanceLedgerV3::new(42, &source, amount, CREATED_AT),
                Err(BalanceLedgerV3Error::InvalidAmount)
            );
        }
    }

    #[test]
    fn state_requires_all_or_no_snapshots() {
        let mut subject = ledger();
        assert_eq!(subject.state(), Ok(BalanceLedgerV3State::Pending));

        subject.before_available = Some(Decimal::from(10));
        assert_eq!(
            subject.state(),
            Err(BalanceLedgerV3Error::IncompleteSnapshots)
        );

        subject.before_frozen = Some(Decimal::from(3));
        subject.after_available = Some(Decimal::from(12));
        subject.after_frozen = Some(Decimal::from(3));
        assert_eq!(subject.state(), Ok(BalanceLedgerV3State::Applied));
    }

    #[test]
    fn transition_records_snapshots_envelope_metadata_and_replay_event() {
        let before = ledger();
        let after = before.transition(command()).unwrap();

        assert_eq!(before.state(), Ok(BalanceLedgerV3State::Pending));
        assert_eq!(after.state(), Ok(BalanceLedgerV3State::Applied));
        assert_eq!(after.before_available, Some(Decimal::from(10)));
        assert_eq!(after.before_frozen, Some(Decimal::from(3)));
        assert_eq!(after.after_available, Some(Decimal::from(12)));
        assert_eq!(after.after_frozen, Some(Decimal::from(3)));
        assert_eq!(after.version, LSN);
        assert_eq!(after.updated_at, APPLIED_AT);
        assert!(before.replay_events().is_empty());

        let [event] = after.replay_events() else {
            panic!("成功迁移应只生成一个 replay event");
        };
        assert_eq!(event.domain_event_type, 1);
        assert_eq!(event.t, 9);
        assert_eq!(event.p, 17);
        assert_eq!(event.lsn, LSN);
        assert_eq!(event.logical_ts, APPLIED_AT);
        assert_eq!(event.entity_id, 42);
        assert_eq!(event.entity_type, BALANCE_LEDGER_V3_ENTITY_TYPE);
    }

    #[test]
    fn transition_rejects_repeat_without_changing_applied_entity() {
        let applied = ledger().transition(command()).unwrap();
        let snapshot = applied.clone();
        assert_eq!(
            applied.transition(command()),
            Err(BalanceLedgerV3Error::AlreadyApplied)
        );
        assert_eq!(applied, snapshot);
    }

    #[test]
    fn transition_rejects_identity_mismatch_atomically() {
        for update in [
            UpdatedEntityPair::new(
                balance("other", 513, 7),
                balance("other", 513, 7).with_position(LSN, 0),
            ),
            UpdatedEntityPair::new(
                balance("party-1", 514, 7),
                balance("party-1", 514, 7).with_position(LSN, 0),
            ),
            UpdatedEntityPair::new(
                balance("party-1", 513, 8),
                balance("party-1", 513, 8).with_position(LSN, 0),
            ),
        ] {
            let subject = ledger();
            let snapshot = subject.clone();
            assert_eq!(
                subject.transition(command_with(update, LSN, CREATED_AT)),
                Err(BalanceLedgerV3Error::BalanceIdentityMismatch)
            );
            assert_eq!(subject, snapshot);
        }

        let subject = ledger();
        let only_before_mismatches = UpdatedEntityPair::new(
            balance("other", 513, 7),
            BalanceV2::new(PartyId::from("party-1"), 513, 7, 12, 3, LSN, CREATED_AT),
        );
        assert_eq!(
            subject.transition(command_with(only_before_mismatches, LSN, CREATED_AT)),
            Err(BalanceLedgerV3Error::BalanceIdentityMismatch)
        );
    }

    #[test]
    fn transition_rejects_invalid_versions_atomically() {
        let subject = ledger();
        let before_too_new = balance("party-1", 513, 7).with_position(LSN + 1, 0);
        let after = BalanceV2::new(PartyId::from("party-1"), 513, 7, 12, 3, LSN, APPLIED_AT);
        assert_eq!(
            subject.transition(command_with(
                UpdatedEntityPair::new(before_too_new, after),
                LSN,
                APPLIED_AT,
            )),
            Err(BalanceLedgerV3Error::BalanceVersionMismatch)
        );

        let wrong_after =
            BalanceV2::new(PartyId::from("party-1"), 513, 7, 12, 3, LSN - 1, APPLIED_AT);
        assert_eq!(
            subject.transition(command_with(
                UpdatedEntityPair::new(balance("party-1", 513, 7), wrong_after),
                LSN,
                APPLIED_AT,
            )),
            Err(BalanceLedgerV3Error::BalanceVersionMismatch)
        );

        let before_at_lsn = balance("party-1", 513, 7).with_position(LSN, 0);
        let after_at_lsn = BalanceV2::new(PartyId::from("party-1"), 513, 7, 12, 3, LSN, APPLIED_AT);
        assert!(
            subject
                .derive_transition(command_with(
                    UpdatedEntityPair::new(before_at_lsn, after_at_lsn),
                    LSN,
                    APPLIED_AT,
                ))
                .is_ok()
        );
        assert_eq!(subject, ledger());
    }

    #[test]
    fn transition_rejects_stale_lsn_and_invalid_times_atomically() {
        let mut stale = ledger();
        stale.version = LSN + 1;
        let stale_snapshot = stale.clone();
        assert_eq!(
            stale.transition(command()),
            Err(BalanceLedgerV3Error::StaleLsn {
                incoming_lsn: LSN,
                current_lsn: LSN + 1,
            })
        );
        assert_eq!(stale, stale_snapshot);

        let subject = ledger();
        let equal_version = {
            let mut value = subject.clone();
            value.version = LSN;
            value
        };
        assert!(equal_version.derive_transition(command()).is_ok());

        let before_time = CREATED_AT - 1;
        let before_time_after =
            BalanceV2::new(PartyId::from("party-1"), 513, 7, 12, 3, LSN, before_time);
        assert_eq!(
            subject.transition(command_with(
                UpdatedEntityPair::new(balance("party-1", 513, 7), before_time_after),
                LSN,
                before_time,
            )),
            Err(BalanceLedgerV3Error::TimeWentBackwards)
        );
        let at_created_after =
            BalanceV2::new(PartyId::from("party-1"), 513, 7, 12, 3, LSN, CREATED_AT);
        assert!(
            subject
                .derive_transition(command_with(
                    UpdatedEntityPair::new(balance("party-1", 513, 7), at_created_after),
                    LSN,
                    CREATED_AT,
                ))
                .is_ok()
        );
        let mismatched_after =
            BalanceV2::new(PartyId::from("party-1"), 513, 7, 12, 3, LSN, APPLIED_AT + 1);
        assert_eq!(
            subject.transition(command_with(
                UpdatedEntityPair::new(balance("party-1", 513, 7), mismatched_after),
                LSN,
                APPLIED_AT,
            )),
            Err(BalanceLedgerV3Error::TimeWentBackwards)
        );
        assert_eq!(subject, ledger());
    }

    #[test]
    fn entity_contract_diff_and_serde_are_stable() {
        let pending = ledger();
        let applied = pending.transition(command()).unwrap();

        assert_eq!(pending.owner_id(), "party-1");
        assert_eq!(pending.op_id(), "party-1");
        assert_eq!(pending.partition(), 1);
        let mut different_partition = pending.clone();
        different_partition.account_id = 514;
        assert_eq!(different_partition.partition(), 2);
        assert_eq!(pending.created_at(), CREATED_AT);
        assert_eq!(pending.updated_at(), CREATED_AT);
        assert_eq!(
            BalanceLedgerV3::four_color_archetype(),
            FourColorArchetype::MomentInterval
        );
        assert_eq!(
            BalanceLedgerV3::mutation_model(),
            EntityMutationModel::AppendOnlyRecord
        );
        assert_eq!(
            BalanceLedgerV3::aggregate_role(),
            AggregateRole::AggregateRoot
        );
        assert_eq!(
            BalanceLedgerV3::financial_classification(),
            FinancialClassification::LedgerEntry
        );
        assert!(BalanceLedgerV3::is_derived());
        assert_eq!(
            BalanceLedgerV3::entity_type(),
            BALANCE_LEDGER_V3_ENTITY_TYPE
        );
        assert_eq!(pending.lsn(), 0);
        assert_eq!(applied.lsn(), LSN);
        assert_eq!(BalanceLedgerV3::replay_field_type("amount"), 1);
        assert_eq!(BalanceLedgerV3::replay_field_type("before_available"), 1);
        assert_eq!(BalanceLedgerV3::replay_field_type("before_frozen"), 1);
        assert_eq!(BalanceLedgerV3::replay_field_type("after_available"), 1);
        assert_eq!(BalanceLedgerV3::replay_field_type("after_frozen"), 1);
        assert_eq!(BalanceLedgerV3::replay_field_type("entry_id"), 0);

        let mut cleared = applied.clone();
        assert_eq!(cleared.replay_events().len(), 1);
        cleared.clear_replay_events();
        assert!(cleared.replay_events().is_empty());

        let created_names: Vec<_> = pending
            .created_field_changes()
            .into_iter()
            .map(|change| change.field_name)
            .collect();
        assert!(created_names.iter().any(|name| name == "amount"));
        assert!(created_names.iter().any(|name| name == "before_available"));
        let diff_names: Vec<_> = pending
            .diff(&applied)
            .into_iter()
            .map(|change| change.field_name)
            .collect();
        assert_eq!(
            diff_names,
            [
                "before_available",
                "before_frozen",
                "after_available",
                "after_frozen",
                "updated_at",
            ]
        );

        let json = serde_json::to_string(&applied).unwrap();
        assert_eq!(
            serde_json::from_str::<BalanceLedgerV3>(&json).unwrap(),
            applied
        );
    }

    #[test]
    fn event_metadata_accessors_remain_compatible() {
        use common_entity::{LogAttr, Shard};

        let event = BalanceLedgerV3Event::BalanceApplied {
            balance_update: balance_update(),
            applied_at: 77,
            lsn: 66,
        };
        assert_eq!(event.partition(), 0);
        assert_eq!(event.lsn(), 66);
        assert_eq!(event.logical_ts(), 77);
    }
}
