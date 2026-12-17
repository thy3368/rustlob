use std::fmt::Debug;

use crate::PartyId;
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

/// 实体的日志位置。派生排序依次比较日志序号和日志内的命令索引。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct EntityVersion {
    pub lsn: u64,
    pub command_index: u32,
}

/// Enhanced entity contract for generating compact replayable entity events.
pub trait Entity: Copy + Debug + Send + Sync + 'static {
    fn entity_id(&self) -> u64;

    ///记录owner
    fn owner_id(&self) -> PartyId;

    ///数据修改者
    fn op_id(&self) -> PartyId;

    fn lsn(&self) -> u64;

    fn command_index(&self) -> u32 {
        0
    }

    /// 返回实体最近一次变更的日志位置。
    #[inline]
    fn version(&self) -> EntityVersion {
        EntityVersion {
            lsn: self.lsn(),
            command_index: self.command_index(),
        }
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
    /// 默认值为 [`EntityMutationModel::VersionedMutable`]。成交、流水等创建后不应
    /// 原地修改的业务事实可声明为 [`EntityMutationModel::AppendOnlyRecord`]。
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
}
