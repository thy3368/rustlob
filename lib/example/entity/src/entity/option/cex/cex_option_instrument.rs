use common_entity::{Entity, EntityFieldChange, FourColorArchetype, TrackDiff};

use crate::entity::common::InlineId;

const CEX_OPTION_INSTRUMENT_ENTITY_TYPE: u8 = 40;

/// CEX option 合约类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CexOptionType {
    /// 看涨期权。
    Call,
    /// 看跌期权。
    Put,
}

impl CexOptionType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Call => "call",
            Self::Put => "put",
        }
    }
}

/// CEX option 合约挂牌状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CexOptionInstrumentStatus {
    /// 可交易。
    Trading,
    /// 暂停交易。
    Halted,
    /// 已到期。
    Expired,
    /// 已下架。
    Delisted,
}

impl CexOptionInstrumentStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Trading => "trading",
            Self::Halted => "halted",
            Self::Expired => "expired",
            Self::Delisted => "delisted",
        }
    }

    pub const fn is_tradable(self) -> bool {
        matches!(self, Self::Trading)
    }
}

/// CEX option 合约规格快照。
///
/// 该实体保存挂牌规则中的稳定事实：标的资产、报价资产、结算资产、到期时间、行权价和
/// Call/Put 类型。订单只引用 `instrument_id`，不复制行权价。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CexOptionInstrument {
    /// 交易所风格合约 ID，例如 `BTC-20260828-100000-PUT`。
    pub instrument_id: InlineId,
    /// 标的资产，例如 `BTC`。
    pub underlying_asset: InlineId,
    /// 权利金报价资产，例如 `USDT`。
    pub quote_asset: InlineId,
    /// 交割或结算资产，例如 `USDT`。
    pub settle_asset: InlineId,
    /// 到期时间，Unix 毫秒。
    pub expiry_time: u64,
    /// 行权价。该价格属于合约规格，不属于订单权利金报价。
    pub strike_price: u64,
    /// Call / Put 类型。
    pub option_type: CexOptionType,
    /// 挂牌状态。
    pub status: CexOptionInstrumentStatus,
    /// 当前合约规格实体版本。
    pub version: u64,
}

impl CexOptionInstrument {
    /// 从已经校验过的业务事实或回放事件构造 CEX option 合约规格快照。
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        instrument_id: InlineId,
        underlying_asset: InlineId,
        quote_asset: InlineId,
        settle_asset: InlineId,
        expiry_time: u64,
        strike_price: u64,
        option_type: CexOptionType,
        status: CexOptionInstrumentStatus,
    ) -> Self {
        Self {
            instrument_id,
            underlying_asset,
            quote_asset,
            settle_asset,
            expiry_time,
            strike_price,
            option_type,
            status,
            version: 1,
        }
    }

    /// 返回该合约当前是否允许普通下单。
    pub fn is_tradable(&self) -> bool {
        self.status.is_tradable()
    }
}

impl TrackDiff for CexOptionInstrument {
    const MAX_FIELD_CHANGES: usize = 7;

    fn created_field_changes(&self) -> Vec<EntityFieldChange> {
        vec![
            EntityFieldChange::new("instrument_id", "", self.instrument_id.as_str()),
            EntityFieldChange::new("underlying_asset", "", self.underlying_asset.as_str()),
            EntityFieldChange::new("quote_asset", "", self.quote_asset.as_str()),
            EntityFieldChange::new("settle_asset", "", self.settle_asset.as_str()),
            EntityFieldChange::new("expiry_time", "", self.expiry_time.to_string()),
            EntityFieldChange::new("strike_price", "", self.strike_price.to_string()),
            EntityFieldChange::new("option_type", "", self.option_type.as_str()),
            EntityFieldChange::new("status", "", self.status.as_str()),
        ]
    }

    fn diff(&self, other: &Self) -> Vec<EntityFieldChange> {
        let mut changes = Vec::with_capacity(0);
        push_change(
            &mut changes,
            "underlying_asset",
            self.underlying_asset.as_str(),
            other.underlying_asset.as_str(),
        );
        push_change(
            &mut changes,
            "quote_asset",
            self.quote_asset.as_str(),
            other.quote_asset.as_str(),
        );
        push_change(
            &mut changes,
            "settle_asset",
            self.settle_asset.as_str(),
            other.settle_asset.as_str(),
        );
        push_change(
            &mut changes,
            "expiry_time",
            self.expiry_time.to_string(),
            other.expiry_time.to_string(),
        );
        push_change(
            &mut changes,
            "strike_price",
            self.strike_price.to_string(),
            other.strike_price.to_string(),
        );
        push_change(
            &mut changes,
            "option_type",
            self.option_type.as_str(),
            other.option_type.as_str(),
        );
        push_change(
            &mut changes,
            "status",
            self.status.as_str(),
            other.status.as_str(),
        );
        changes
    }
    fn track_update_event_from_into(
        &self,
        old: &Self,
        metadata: &common_entity::LogEntryMetadata,
        event: &mut common_entity::ReplayableDomainEvent,
    ) -> Result<(), common_entity::EntityError> {
        common_entity::project_update_event_from_diff(self, old, metadata, event)
    }
}

impl CexOptionInstrument {
    pub fn partition(&self) -> u8 {
        todo!()
    }
}

impl Entity for CexOptionInstrument {
    fn entity_id(&self) -> u64 {
        common_entity::stable_string_entity_id(self.instrument_id.as_str())
    }

    fn owner_id(&self) -> common_entity::PartyId {
        common_entity::PartyId::default()
    }

    fn op_id(&self) -> common_entity::PartyId {
        self.owner_id()
    }

    fn is_derived() -> bool {
        false
    }

    fn entity_type() -> u8 {
        CEX_OPTION_INSTRUMENT_ENTITY_TYPE
    }

    fn four_color_archetype() -> FourColorArchetype
    where
        Self: Sized,
    {
        FourColorArchetype::Description
    }

    fn lsn(&self) -> u64 {
        self.version
    }

    fn replay_field_type(field_name: &str) -> u8 {
        match field_name {
            "expiry_time" | "strike_price" => 1,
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

fn push_change(
    changes: &mut Vec<EntityFieldChange>,
    field_name: &'static str,
    old_value: impl Into<String>,
    new_value: impl Into<String>,
) {
    let old_value = old_value.into();
    let new_value = new_value.into();
    if old_value != new_value {
        changes.push(EntityFieldChange::new(field_name, old_value, new_value));
    }
}
