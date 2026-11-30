use common_entity::{
    AggregateRole, CommandMetadata, Entity, EntityError, EntityFieldChange, FourColorArchetype,
    Fsm, LogAttr, ReplayBackedDomainEvent, ReplayableDomainEvent, Shard, TrackDiff,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

const ACCOUNT_ENTITY_TYPE: u8 = 1;

/// 账户主档生命周期状态。
///
/// `Frozen` 明确表示账户被风控冻结；`Closed` 是预留终态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccountStatus {
    /// 账户可正常交易和资金操作。
    Active,
    /// 账户被风控冻结，禁止交易和资金操作。
    Frozen,
    /// 账户已关闭。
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

/// 账户生命周期事件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpotAccountEvent {
    /// 因风控要求冻结激活账户。
    FreezeForRisk { timestamp: u64, lsn: u64 },
    /// 解除风控冻结，使账户恢复激活。
    UnfreezeFromRisk { timestamp: u64, lsn: u64 },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpotAccountDomainEvent {
    FrozenForRisk { replay_event: ReplayableDomainEvent },
    UnfrozenFromRisk { replay_event: ReplayableDomainEvent },
}
impl ReplayBackedDomainEvent<SpotAccountEvent> for SpotAccountDomainEvent {
    fn domain_event_type(command: &SpotAccountEvent) -> u8 {
        match command {
            SpotAccountEvent::FreezeForRisk { .. } => 1,
            SpotAccountEvent::UnfreezeFromRisk { .. } => 2,
        }
    }
    fn from_command(command: SpotAccountEvent, replay_event: ReplayableDomainEvent) -> Self {
        match command {
            SpotAccountEvent::FreezeForRisk { .. } => Self::FrozenForRisk { replay_event },
            SpotAccountEvent::UnfreezeFromRisk { .. } => Self::UnfrozenFromRisk { replay_event },
        }
    }
    fn replayable_event(&self) -> &ReplayableDomainEvent {
        match self {
            Self::FrozenForRisk { replay_event } | Self::UnfrozenFromRisk { replay_event } => {
                replay_event
            }
        }
    }
}

impl Shard for SpotAccountEvent {
    fn partition(&self) -> u8 {
        0
    }
}
impl LogAttr for SpotAccountEvent {
    fn lsn(&self) -> u64 {
        match self {
            Self::FreezeForRisk { lsn, .. } | Self::UnfreezeFromRisk { lsn, .. } => *lsn,
        }
    }
    fn logical_ts(&self) -> u64 {
        match self {
            Self::FreezeForRisk { timestamp, .. } | Self::UnfreezeFromRisk { timestamp, .. } => {
                *timestamp
            }
        }
    }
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
    /// 事件 LSN 早于账户已经应用的全局 command LSN。
    #[error("stale lsn {incoming_lsn}; current lsn is {current_lsn}")]
    StaleLsn { incoming_lsn: u64, current_lsn: u64 },
}

/// 交易账户主档。
///
/// `Account` 属于 `Party/Place/Thing`，表达用户与账户生命周期，不承载某个币种的余额。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpotAccount {
    replay_events: Vec<ReplayableDomainEvent>,
    /// 账户 ID。
    pub account_id: u64,
    /// 用户 ID 或业务主体 ID。
    pub party_id: crate::entity::common::PartyId,
    /// 账户生命周期状态。
    pub status: AccountStatus,
    /// 账户创建时间，单位为 Unix 纳秒。
    pub created_at: u64,
    /// 账户最后更新时间，单位为 Unix 纳秒。
    pub updated_at: u64,
    /// 当前账户实体版本。
    pub version: u64,
}

impl SpotAccount {
    /// 从已经校验过的业务事实或回放事件装配账户主档。
    ///
    /// 该构造器只装配事实，不承担业务校验；风控冻结/解冻应通过 FSM 事件完成。
    pub fn new(
        account_id: u64,
        party_id: crate::entity::common::PartyId,
        status: AccountStatus,
        version: u64,
    ) -> Self {
        Self {
            replay_events: Vec::new(),
            account_id,
            party_id,
            status,
            created_at: 0,
            updated_at: 0,
            version,
        }
    }

    /// 返回账户当前是否处于可交易、可资金操作的激活状态。
    pub fn is_active(&self) -> bool {
        self.status == AccountStatus::Active
    }

    /// 返回账户当前是否处于风控冻结状态。
    pub fn is_frozen(&self) -> bool {
        self.status == AccountStatus::Frozen
    }

    /// 返回账户当前是否已经关闭。
    pub fn is_closed(&self) -> bool {
        self.status == AccountStatus::Closed
    }

    /// 返回账户当前是否允许交易和资金操作。
    pub fn allows_trading_and_funding(&self) -> bool {
        self.is_active()
    }
}

impl Fsm for SpotAccount {
    type State = AccountStatus;
    type Command = SpotAccountEvent;
    type DomainEvent = SpotAccountDomainEvent;
    type Output = ();
    type Error = SpotAccountError;

    /// 应用账户风控生命周期事件。
    ///
    /// `Active` 只接受冻结事件并转为 `Frozen`，`Frozen` 只接受解冻事件并转为
    /// `Active`；`Closed` 是终态，拒绝全部事件。事件时间不得早于创建时间或当前更新时间。
    /// 成功输出为空，并在所有校验完成后同时提交状态、事件时间和全局 command LSN；
    /// LSN 可以跳号，同一 command 的连续合法迁移可以复用同一 LSN；
    /// 任一错误都不会修改实体。
    fn transition_working(
        &mut self,
        metadata: CommandMetadata,
        event: Self::Command,
    ) -> Result<(Self::State, Self::Output), Self::Error> {
        let (next_status, timestamp, lsn) = match (self.status, event) {
            (AccountStatus::Active, SpotAccountEvent::FreezeForRisk { .. }) => {
                (AccountStatus::Frozen, metadata.logical_ts, metadata.lsn)
            }
            (AccountStatus::Frozen, SpotAccountEvent::UnfreezeFromRisk { .. }) => {
                (AccountStatus::Active, metadata.logical_ts, metadata.lsn)
            }
            (state, event) => {
                return Err(SpotAccountError::InvalidTransition { state, event });
            }
        };

        let earliest_allowed = self.created_at.max(self.updated_at);
        if timestamp < earliest_allowed {
            return Err(SpotAccountError::TimestampRegression {
                timestamp,
                earliest_allowed,
            });
        }
        if lsn < self.version {
            return Err(SpotAccountError::StaleLsn {
                incoming_lsn: lsn,
                current_lsn: self.version,
            });
        }

        self.status = next_status;
        self.updated_at = timestamp;
        self.version = lsn;

        Ok((next_status, ()))
    }
}

impl TrackDiff for SpotAccount {
    fn created_field_changes(&self) -> Vec<EntityFieldChange> {
        vec![
            EntityFieldChange::new("account_id", "", self.account_id.to_string()),
            EntityFieldChange::new("party_id", "", self.party_id.to_string()),
            EntityFieldChange::new("status", "", self.status.as_str()),
        ]
    }

    fn diff(&self, other: &Self) -> Vec<EntityFieldChange> {
        let mut changes = Vec::with_capacity(0);
        if self.party_id != other.party_id {
            changes.push(EntityFieldChange::new(
                "party_id",
                self.party_id.to_string(),
                other.party_id.to_string(),
            ));
        }
        if self.status != other.status {
            changes.push(EntityFieldChange::new(
                "status",
                self.status.as_str(),
                other.status.as_str(),
            ));
        }
        changes
    }
}

impl common_entity::Shard for SpotAccount {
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
        todo!()
    }

    fn op_id(&self) -> String {
        todo!()
    }

    fn is_derived() -> bool {
        false
    }

    fn entity_type() -> u8 {
        ACCOUNT_ENTITY_TYPE
    }

    fn four_color_archetype() -> FourColorArchetype
    where
        Self: Sized,
    {
        FourColorArchetype::PartyPlaceThing
    }

    fn aggregate_role() -> AggregateRole
    where
        Self: Sized,
    {
        AggregateRole::AggregateRoot
    }

    fn lsn(&self) -> u64 {
        self.version
    }
    fn replay_field_type(field_name: &str) -> u8 {
        match field_name {
            "account_id" | "party_id" => 1,
            "status" => 0,
            _ => 0,
        }
    }

    fn created_at(&self) -> u64 {
        todo!()
    }

    fn updated_at(&self) -> u64 {
        todo!()
    }
}

#[cfg(test)]
mod tests {
    use common_entity::{AggregateRole, FourColorArchetype, Fsm, LogAttr, Shard};

    use super::*;

    fn account(status: AccountStatus, version: u64) -> SpotAccount {
        SpotAccount {
            replay_events: Vec::new(),
            account_id: 1001,
            party_id: crate::entity::common::PartyId::from("513"),
            status,
            created_at: 10,
            updated_at: 20,
            version,
        }
    }

    fn assert_rejected_without_mutation(
        mut account: SpotAccount,
        event: SpotAccountEvent,
        expected: SpotAccountError,
    ) {
        let before = account.clone();
        assert_eq!(account.transition(event), Err(expected));
        assert_eq!(account, before);
    }

    #[test]
    fn constructor_preserves_status_and_queries() {
        let active = SpotAccount::new(1001, "513".into(), AccountStatus::Active, 3);
        let frozen = SpotAccount::new(1001, "513".into(), AccountStatus::Frozen, 4);
        let closed = SpotAccount::new(1001, "513".into(), AccountStatus::Closed, 5);

        assert!(active.is_active());
        assert!(active.allows_trading_and_funding());
        assert!(frozen.is_frozen());
        assert!(!frozen.allows_trading_and_funding());
        assert!(closed.is_closed());
        assert!(!closed.allows_trading_and_funding());
        assert_eq!((active.created_at, active.updated_at), (0, 0));
        assert_eq!(
            SpotAccount::four_color_archetype(),
            FourColorArchetype::PartyPlaceThing
        );
        assert_eq!(SpotAccount::aggregate_role(), AggregateRole::AggregateRoot);
    }

    #[test]
    fn every_event_exposes_log_metadata_and_default_route() {
        for event in [
            SpotAccountEvent::FreezeForRisk {
                timestamp: 7,
                lsn: 9,
            },
            SpotAccountEvent::UnfreezeFromRisk {
                timestamp: 7,
                lsn: 9,
            },
        ] {
            assert_eq!(event.lsn(), 9);
            assert_eq!(event.logical_ts(), 7);
            assert_eq!(event.topic(), 0);
            assert_eq!(event.partition(), 0);
        }
    }

    #[test]
    fn freeze_for_risk_transitions_active_account_atomically() {
        let mut account = account(AccountStatus::Active, 7);
        let identity_before = (
            account.account_id,
            account.party_id.clone(),
            account.created_at,
        );

        assert_eq!(
            account
                .transition(SpotAccountEvent::FreezeForRisk {
                    timestamp: 25,
                    lsn: 8
                })
                .map(|transition| (transition.state, transition.output)),
            Ok((AccountStatus::Frozen, ()))
        );
        assert_eq!(
            (account.status, account.updated_at, account.version),
            (AccountStatus::Frozen, 25, 8)
        );
        assert_eq!(
            (account.account_id, account.party_id, account.created_at),
            identity_before
        );
    }

    #[test]
    fn unfreeze_from_risk_transitions_frozen_account_atomically() {
        let mut account = account(AccountStatus::Frozen, 9);
        let identity_before = (
            account.account_id,
            account.party_id.clone(),
            account.created_at,
        );

        assert_eq!(
            account
                .transition(SpotAccountEvent::UnfreezeFromRisk {
                    timestamp: 30,
                    lsn: 10
                })
                .map(|transition| (transition.state, transition.output)),
            Ok((AccountStatus::Active, ()))
        );
        assert_eq!(
            (account.status, account.updated_at, account.version),
            (AccountStatus::Active, 30, 10)
        );
        assert_eq!(
            (account.account_id, account.party_id, account.created_at),
            identity_before
        );
    }

    #[test]
    fn invalid_state_event_matrix_is_rejected_without_mutation() {
        let cases = [
            (
                AccountStatus::Active,
                SpotAccountEvent::UnfreezeFromRisk {
                    timestamp: 20,
                    lsn: 4,
                },
            ),
            (
                AccountStatus::Frozen,
                SpotAccountEvent::FreezeForRisk {
                    timestamp: 20,
                    lsn: 4,
                },
            ),
            (
                AccountStatus::Closed,
                SpotAccountEvent::FreezeForRisk {
                    timestamp: 20,
                    lsn: 4,
                },
            ),
            (
                AccountStatus::Closed,
                SpotAccountEvent::UnfreezeFromRisk {
                    timestamp: 20,
                    lsn: 4,
                },
            ),
        ];

        for (state, event) in cases {
            assert_rejected_without_mutation(
                account(state, 3),
                event,
                SpotAccountError::InvalidTransition { state, event },
            );
        }
    }

    #[test]
    fn timestamp_regression_is_rejected_without_mutation() {
        let mut created_at_is_latest = account(AccountStatus::Active, 3);
        created_at_is_latest.created_at = 30;
        created_at_is_latest.updated_at = 20;
        assert_rejected_without_mutation(
            created_at_is_latest,
            SpotAccountEvent::FreezeForRisk {
                timestamp: 29,
                lsn: 4,
            },
            SpotAccountError::TimestampRegression {
                timestamp: 29,
                earliest_allowed: 30,
            },
        );

        assert_rejected_without_mutation(
            account(AccountStatus::Frozen, 3),
            SpotAccountEvent::UnfreezeFromRisk {
                timestamp: 19,
                lsn: 4,
            },
            SpotAccountError::TimestampRegression {
                timestamp: 19,
                earliest_allowed: 20,
            },
        );
    }

    #[test]
    fn command_lsn_can_jump_repeat_and_reach_max_while_stale_is_atomic() {
        let mut subject = account(AccountStatus::Active, 4);
        subject
            .apply(SpotAccountEvent::FreezeForRisk {
                timestamp: 20,
                lsn: 20,
            })
            .unwrap();
        subject
            .apply(SpotAccountEvent::UnfreezeFromRisk {
                timestamp: 20,
                lsn: 20,
            })
            .unwrap();
        assert_eq!(subject.version, 20);

        assert_rejected_without_mutation(
            subject,
            SpotAccountEvent::FreezeForRisk {
                timestamp: 20,
                lsn: 19,
            },
            SpotAccountError::StaleLsn {
                incoming_lsn: 19,
                current_lsn: 20,
            },
        );

        let mut max = account(AccountStatus::Active, u64::MAX);
        max.apply(SpotAccountEvent::FreezeForRisk {
            timestamp: 20,
            lsn: u64::MAX,
        })
        .unwrap();
        assert_eq!(max.version, u64::MAX);
    }

    #[test]
    fn apply_reuses_transition_and_only_discards_output() {
        let mut transitioned = account(AccountStatus::Active, 7);
        let mut applied = transitioned.clone();
        let event = SpotAccountEvent::FreezeForRisk {
            timestamp: 25,
            lsn: 8,
        };

        assert_eq!(
            transitioned
                .transition(event.clone())
                .map(|transition| (transition.state, transition.output)),
            Ok((AccountStatus::Frozen, ()))
        );
        applied.apply(event).unwrap();
        assert_eq!(applied, transitioned);
    }

    #[test]
    fn entity_replay_uses_status_field() {
        let active = account(AccountStatus::Active, 1);
        let frozen = account(AccountStatus::Frozen, 2);

        assert_eq!(
            active.created_field_changes(),
            vec![
                EntityFieldChange::new("account_id", "", "1001"),
                EntityFieldChange::new("party_id", "", "513"),
                EntityFieldChange::new("status", "", "active"),
            ]
        );
        assert_eq!(
            active.diff(&frozen),
            vec![EntityFieldChange::new("status", "active", "frozen")]
        );
        assert_eq!(SpotAccount::replay_field_type("status"), 0);
        assert_eq!(SpotAccount::replay_field_type("account_id"), 1);
        assert_eq!(SpotAccount::replay_field_type("party_id"), 1);
    }

    #[test]
    fn entity_id_follows_account_id_and_shard_follows_party_id() {
        let account = account(AccountStatus::Active, 1);
        assert_eq!(account.entity_id(), 1001);
        assert_eq!(account.topic(), 0);
        assert_eq!(
            account.partition(),
            (common_entity::stable_string_entity_id(account.party_id.as_ref()) % 256) as u8
        );
    }
}
