use std::fmt::Debug;

use crate::entity_v2::shard::{LogAttr, Shard};
use crate::{
    EntityChangeType, EntityError, EntityFieldChange, ReplayFieldChange, ReplayableDomainEvent,
};

/// 四色建模中的实体原型分类。
///
/// 该分类只表达领域建模语义，用于标注实体在业务模型里的角色。
/// 它不参与 replay 事件编码、实体类型码分配，也不承诺持久化格式语义。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FourColorArchetype {
    /// Moment-Interval：记录一次业务活动、事件或时间区间。主建模的主线
    MomentInterval,
    /// Party-Place-Thing：业务中的人、地点、物或组织等核心对象。
    PartyPlaceThing,
    /// Role：某个 Party/Place/Thing 在特定上下文中的角色。
    Role,
    /// Description：用于描述、分类或定价等相对稳定的说明性信息。
    Description,
    /// 尚未分类，作为旧实体和未治理实体的默认值。
    Unclassified,
}

impl FourColorArchetype {
    /// 返回稳定的业务标签字符串。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MomentInterval => "moment_interval",
            Self::PartyPlaceThing => "party_place_thing",
            Self::Role => "role",
            Self::Description => "description",
            Self::Unclassified => "unclassified",
        }
    }
}

/// 实体的变更模型分类。
///
/// 该分类只描述实体状态如何随业务事件演进。
/// 它独立于四色建模分类，也不参与 replay 事件编码、实体类型码分配或持久化格式语义。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntityMutationModel {
    /// 可版本化修改的当前状态实体。
    ///
    /// 这种实体有稳定 identity，同一个实体会随着业务命令从版本 `n` 演进到 `n + 1`。
    /// 它通常是业务事实来源，系统关心的是“这个实体现在处于什么状态”，同时通过 replay
    /// 事件保留状态变化过程。
    ///
    /// 典型例子：订单、余额、仓位、账户。
    VersionedMutable,
    /// 追加记录。
    ///
    /// 这种实体代表一条已经发生的业务事实，创建后通常不再修改。后续修正不应该原地改写
    /// 旧记录，而应该追加新的冲正、补偿或关联记录。
    ///
    /// 时点快照也属于追加记录：每个截面作为一条新记录写入，而不是原地修改旧快照。
    /// 实体是否由其他事实派生，应通过 [`Entity::is_derived`] 独立表达。
    ///
    /// 典型例子：成交、资金流水、结算流水、审计记录、时点快照。
    AppendOnlyRecord,
}

impl EntityMutationModel {
    /// 返回稳定的变更模型标签字符串。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::VersionedMutable => "versioned_mutable",
            Self::AppendOnlyRecord => "append_only_record",
        }
    }
}

/// 实体在财务/账务链路中的语义分类。
///
/// 该分类独立于四色建模、变更模型与聚合角色，只表达实体在账务语义里的职责。
/// 它不参与 replay 事件编码、实体类型码分配，也不承诺持久化格式语义。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FinancialClassification {
    /// 尚未分类，作为旧实体和未治理实体的默认值。
    Unclassified,
    /// 业务凭证：描述业务事实本身，不直接等于入账结果。
    BusinessVoucher,
    /// 记账凭证：描述应如何入账，是账务编排依据。
    AccountingVoucher,
    /// 账本流水：描述已落账的余额或账本变化结果。
    LedgerEntry,
}

impl FinancialClassification {
    /// 返回稳定的财务分类标签字符串。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unclassified => "unclassified",
            Self::BusinessVoucher => "business_voucher",
            Self::AccountingVoucher => "accounting_voucher",
            Self::LedgerEntry => "ledger_entry",
        }
    }
}

/// 实体在聚合边界中的业务角色分类。
///
/// 该分类只表达领域建模中的聚合语义，不参与 replay 事件编码、实体类型码分配
/// 或持久化格式语义。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AggregateRole {
    /// 尚未分类，作为旧实体和未治理实体的默认值。
    Unclassified,
    /// 聚合根。
    ///
    /// 本聚合对外业务入口与一致性边界由根统一承担。
    /// 典型例子：订单、账户、仓位。
    AggregateRoot,
    /// 聚合成员。
    ///
    /// 成员只供聚合根在聚合内部驱动、装配和维护不变量时使用，
    /// 不作为对外业务入口，也不应被 use case 直接依赖为主业务入口。
    /// 典型例子：owned object、聚合内明细项。
    AggregateMember,
}

impl AggregateRole {
    /// 返回稳定的聚合角色标签字符串。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unclassified => "unclassified",
            Self::AggregateRoot => "aggregate_root",
            Self::AggregateMember => "aggregate_member",
        }
    }
}

/// Enhanced entity contract for generating compact replayable entity events.
pub trait Entity: Shard + Clone + Debug + Send + Sync + 'static {
    /// 将已成功投影的 replay event 追加到实体运行时事件历史。
    fn append_event(&mut self, event: ReplayableDomainEvent);

    /// 返回实体按追加顺序保存的 replay event 历史。
    fn replay_events(&self) -> &[ReplayableDomainEvent];

    /// 清空仅属于当前 use case 的 transient replay event history。
    fn clear_replay_events(&mut self);

    fn entity_id(&self) -> u64;

    ///记录owner
    fn owner_id(&self) -> String;

    ///数据修改者
    fn op_id(&self) -> String;

    fn lsn(&self) -> u64;

    fn command_index(&self) -> u32 {
        0
    }

    fn created_at(&self) -> u64;

    fn updated_at(&self) -> u64;

    ///true/derive
    fn is_derived() -> bool;

    fn entity_type() -> u8
    where
        Self: Sized;

    /// 返回实体在四色建模中的业务原型分类。
    ///
    /// 该元数据只用于领域建模治理，不参与 replay 事件编码、实体类型码或持久化语义。
    #[inline]
    fn four_color_archetype() -> FourColorArchetype
    where
        Self: Sized,
    {
        FourColorArchetype::Unclassified
    }

    /// 返回实体状态随业务事件演进的变更模型。
    ///
    /// 默认值是 [`EntityMutationModel::VersionedMutable`]，因为当前 [`Entity`] trait
    /// 内建了 `entity_version`、`diff`、`track_update_event` 和 `track_delete_event`，
    /// 语义上更接近“同一个实体通过版本递增发生状态变化”。
    ///
    /// 该元数据只用于领域模型治理，不改变 `track_create_event`、`track_update_event`
    /// 或 `track_delete_event` 的运行行为。若实体是成交、流水、审计记录等创建后不应原地修改的
    /// 业务事实或时点截面，应 override 为 [`EntityMutationModel::AppendOnlyRecord`]。
    /// 实体是否由其他事实派生，由 [`Entity::is_derived`] 独立表达，不属于变更模型。
    #[inline]
    fn mutation_model() -> EntityMutationModel
    where
        Self: Sized,
    {
        EntityMutationModel::VersionedMutable
    }

    /// 返回实体在财务/账务链路中的语义分类。
    ///
    /// 默认值是 [`FinancialClassification::Unclassified`]，用于兼容旧实体和未治理实体。
    ///
    /// [`FinancialClassification::BusinessVoucher`] 表示实体描述业务事实本身，不直接等于入账结果；
    /// [`FinancialClassification::AccountingVoucher`] 表示实体描述应如何入账，是账务编排依据；
    /// [`FinancialClassification::LedgerEntry`] 表示实体描述已落账的余额或账本变化结果。
    ///
    /// 该元数据只用于领域建模治理，不参与 replay 事件编码、实体类型码分配或持久化语义。
    #[inline]
    fn financial_classification() -> FinancialClassification
    where
        Self: Sized,
    {
        FinancialClassification::Unclassified
    }

    /// 返回实体在聚合边界中的业务角色。
    ///
    /// 默认值是 [`AggregateRole::Unclassified`]，用于兼容旧实体和未治理实体。
    ///
    /// 该元数据只用于领域模型治理，不改变 replay、实体类型码或持久化语义。
    /// 若实体是聚合边界对外暴露的一致性根，并统一承担本聚合的对外业务入口，
    /// 应 override 为 [`AggregateRole::AggregateRoot`]；
    /// 若实体只在某个聚合内部存在，应 override 为 [`AggregateRole::AggregateMember`]。
    /// `AggregateMember` 只表达聚合内部存在，不应被 use case 直接依赖为主业务入口，
    /// 也不应直接访问、装载、调用或导航到其它聚合；
    /// 聚合间协作逻辑不应下放到成员对象。
    #[inline]
    fn aggregate_role() -> AggregateRole
    where
        Self: Sized,
    {
        AggregateRole::Unclassified
    }

    #[inline]
    fn replay_field_type(_field_name: &str) -> u8 {
        0
    }
}

/// 已定序 command 为 replay 投影提供的确定性元数据。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReplayEventMetadata {
    pub topic: u8,
    pub partition: u8,
    pub lsn: u64,
    pub command_index: u32,
    pub logical_ts: u64,
}

impl ReplayEventMetadata {
    #[inline]
    pub const fn new(
        topic: u8,
        partition: u8,
        lsn: u64,
        command_index: u32,
        logical_ts: u64,
    ) -> Self {
        Self {
            topic,
            partition,
            lsn,
            command_index,
            logical_ts,
        }
    }

    #[inline]
    pub fn from_log_attr(log: &impl LogAttr) -> Self {
        Self::new(
            log.topic(),
            log.partition(),
            log.lsn(),
            log.command_index(),
            log.logical_ts(),
        )
    }
}

pub trait TrackDiff: Entity {
    fn diff(&self, other: &Self) -> Vec<EntityFieldChange>;

    /// 将 update event 投影到调用方提供的缓冲区。
    ///
    /// 默认实现保持与 [`TrackDiff::track_update_event_from`] 兼容；需要避免分配的实体可以覆盖该
    /// 方法，并复用 `event.field_changes` 的既有容量。
    #[inline]
    fn track_update_event_from_into(
        &self,
        old_state: &Self,
        metadata: ReplayEventMetadata,
        event: &mut ReplayableDomainEvent,
    ) -> Result<(), EntityError>
    where
        Self: Sized,
    {
        *event = self.track_update_event_from(old_state, metadata)?;
        Ok(())
    }

    #[inline]
    fn created_field_changes(&self) -> Vec<EntityFieldChange> {
        Vec::with_capacity(0)
    }

    #[inline]
    fn track_create_event(
        &self,
        metadata: ReplayEventMetadata,
    ) -> Result<ReplayableDomainEvent, EntityError>
    where
        Self: Sized,
    {
        Ok(build_event::<Self>(
            self,
            metadata,
            0,
            0,
            EntityChangeType::Created,
            self.created_field_changes(),
        ))
    }

    /// 使用显式前驱与当前日志位置确定性投影 update event。
    fn track_update_event_from(
        &self,
        old_state: &Self,
        metadata: ReplayEventMetadata,
    ) -> Result<ReplayableDomainEvent, EntityError>
    where
        Self: Sized,
    {
        ensure_same_entity(old_state, self)?;
        let changes = old_state.diff(self);
        if changes.is_empty() {
            return Err(EntityError::NoChangesDetected);
        }
        Ok(build_event::<Self>(
            self,
            metadata,
            old_state.lsn(),
            old_state.command_index(),
            EntityChangeType::Updated,
            changes,
        ))
    }

    #[inline]
    fn track_delete_event(
        &self,
        metadata: ReplayEventMetadata,
    ) -> Result<ReplayableDomainEvent, EntityError>
    where
        Self: Sized,
    {
        Ok(build_event::<Self>(
            self,
            metadata,
            self.lsn(),
            self.command_index(),
            EntityChangeType::Deleted,
            Vec::new(),
        ))
    }
}

fn build_event<T: TrackDiff>(
    entity: &T,
    metadata: ReplayEventMetadata,
    previous_lsn: u64,
    previous_command_index: u32,
    change_type: EntityChangeType,
    changes: Vec<EntityFieldChange>,
) -> ReplayableDomainEvent {
    let mut event = ReplayableDomainEvent::new_at(
        metadata.topic,
        metadata.partition,
        metadata.logical_ts,
        previous_lsn,
        previous_command_index,
        metadata.lsn,
        metadata.command_index,
        entity.entity_id(),
        T::entity_type(),
        change_type.as_tag(),
    );
    for change in changes {
        let field_type = T::replay_field_type(change.field_name.as_ref());
        event.add_field_change(ReplayFieldChange::from_entity_field_change(
            &change, field_type,
        ));
    }
    event
}

#[inline]
fn ensure_same_entity<T>(old_state: &T, new_state: &T) -> Result<(), EntityError>
where
    T: Entity,
{
    let expected = old_state.entity_id().to_string();
    let actual = new_state.entity_id().to_string();
    if expected == actual {
        Ok(())
    } else {
        Err(EntityError::EntityIdMismatch { expected, actual })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TestEntity {
        id: u64,
        lsn: u64,
        command_index: u32,
        value: u64,
        events: Vec<ReplayableDomainEvent>,
    }

    impl Shard for TestEntity {
        fn topic(&self) -> u8 {
            90
        }

        fn partition(&self) -> u8 {
            91
        }
    }

    impl Entity for TestEntity {
        fn append_event(&mut self, event: ReplayableDomainEvent) {
            self.events.push(event);
        }

        fn replay_events(&self) -> &[ReplayableDomainEvent] {
            &self.events
        }
        fn clear_replay_events(&mut self) {
            self.events.clear();
        }

        fn entity_id(&self) -> u64 {
            self.id
        }

        fn owner_id(&self) -> String {
            "owner".into()
        }

        fn op_id(&self) -> String {
            "operator".into()
        }

        fn lsn(&self) -> u64 {
            self.lsn
        }

        fn command_index(&self) -> u32 {
            self.command_index
        }

        fn created_at(&self) -> u64 {
            1
        }

        fn updated_at(&self) -> u64 {
            2
        }

        fn is_derived() -> bool {
            false
        }

        fn entity_type() -> u8 {
            92
        }

        fn replay_field_type(field_name: &str) -> u8 {
            u8::from(field_name == "value") + 6
        }
    }

    impl TrackDiff for TestEntity {
        fn diff(&self, other: &Self) -> Vec<EntityFieldChange> {
            (self.value != other.value)
                .then(|| {
                    EntityFieldChange::new("value", self.value.to_string(), other.value.to_string())
                })
                .into_iter()
                .collect()
        }

        fn created_field_changes(&self) -> Vec<EntityFieldChange> {
            vec![EntityFieldChange::new("value", "", self.value.to_string())]
        }
    }

    fn entity(id: u64, lsn: u64, command_index: u32, value: u64) -> TestEntity {
        TestEntity {
            id,
            lsn,
            command_index,
            value,
            events: Vec::new(),
        }
    }

    fn metadata() -> ReplayEventMetadata {
        ReplayEventMetadata::new(3, 4, 20, 5, 30)
    }

    #[test]
    fn mutation_model_labels_cover_the_two_supported_models() {
        assert_eq!(
            EntityMutationModel::VersionedMutable.as_str(),
            "versioned_mutable"
        );
        assert_eq!(
            EntityMutationModel::AppendOnlyRecord.as_str(),
            "append_only_record"
        );
    }

    #[test]
    fn create_uses_complete_command_metadata_and_field_type() {
        let event = entity(7, 99, 8, 11).track_create_event(metadata()).unwrap();

        assert_eq!((event.t, event.p), (3, 4));
        assert_eq!((event.lsn, event.command_index), (20, 5));
        assert_eq!((event.previous_lsn, event.previous_command_index), (0, 0));
        assert_eq!(event.logical_ts, 30);
        assert_eq!((event.entity_id, event.entity_type), (7, 92));
        assert!(event.is_created());
        assert_eq!(event.field_changes[0].field_type, 7);
    }

    #[test]
    fn update_uses_before_position_and_rejects_invalid_pairs() {
        let before = entity(7, 10, 2, 11);
        let after = entity(7, 20, 5, 12);
        let event = after.track_update_event_from(&before, metadata()).unwrap();

        assert_eq!((event.previous_lsn, event.previous_command_index), (10, 2));
        assert_eq!((event.lsn, event.command_index), (20, 5));
        assert!(event.is_updated());
        assert_eq!(event.field_changes[0].old_value_bytes(), b"11");
        assert_eq!(event.field_changes[0].new_value_bytes(), b"12");
        assert_eq!(
            entity(8, 20, 5, 12).track_update_event_from(&before, metadata()),
            Err(EntityError::EntityIdMismatch {
                expected: "7".into(),
                actual: "8".into(),
            })
        );
        assert_eq!(
            before.track_update_event_from(&before, metadata()),
            Err(EntityError::NoChangesDetected)
        );
    }

    #[test]
    fn delete_uses_current_entity_as_predecessor() {
        let event = entity(7, 10, 2, 11).track_delete_event(metadata()).unwrap();

        assert_eq!((event.previous_lsn, event.previous_command_index), (10, 2));
        assert_eq!((event.lsn, event.command_index), (20, 5));
        assert!(event.is_deleted());
        assert!(event.field_changes.is_empty());
    }

    #[test]
    fn identical_projection_inputs_produce_identical_events() {
        let entity = entity(7, 10, 2, 11);
        assert_eq!(
            entity.track_create_event(metadata()),
            entity.track_create_event(metadata())
        );
    }
}
