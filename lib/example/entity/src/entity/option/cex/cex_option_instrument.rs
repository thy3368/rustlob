use common_entity::{Entity, FourColorArchetype};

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

impl CexOptionInstrument {
    pub const FIELD_COUNT: u16 = 9;
    fn write_fields(
        &self,
        before: Option<&Self>,
        event: &mut common_entity::ReplayableDomainEventV7<&common_entity::Bump>,
    ) -> Result<(), common_entity::ReplayErrorV7> {
        if before.is_none_or(|old| old.instrument_id != self.instrument_id) {
            event.add_str(
                1,
                before.map(|old| old.instrument_id.as_str()),
                Some(self.instrument_id.as_str()),
            )?;
        }
        if before.is_none_or(|old| old.underlying_asset != self.underlying_asset) {
            event.add_str(
                2,
                before.map(|old| old.underlying_asset.as_str()),
                Some(self.underlying_asset.as_str()),
            )?;
        }
        if before.is_none_or(|old| old.quote_asset != self.quote_asset) {
            event.add_str(
                3,
                before.map(|old| old.quote_asset.as_str()),
                Some(self.quote_asset.as_str()),
            )?;
        }
        if before.is_none_or(|old| old.settle_asset != self.settle_asset) {
            event.add_str(
                4,
                before.map(|old| old.settle_asset.as_str()),
                Some(self.settle_asset.as_str()),
            )?;
        }
        if before.is_none_or(|old| old.expiry_time != self.expiry_time) {
            event.add_u64(5, before.map(|old| old.expiry_time), Some(self.expiry_time))?;
        }
        if before.is_none_or(|old| old.strike_price != self.strike_price) {
            event.add_u64(
                6,
                before.map(|old| old.strike_price),
                Some(self.strike_price),
            )?;
        }
        if before.is_none_or(|old| old.option_type != self.option_type) {
            event.add_u32(
                7,
                before.map(|old| old.option_type as u32),
                Some(self.option_type as u32),
            )?;
        }
        if before.is_none_or(|old| old.status != self.status) {
            event.add_u32(
                8,
                before.map(|old| old.status as u32),
                Some(self.status as u32),
            )?;
        }
        if before.is_none_or(|old| old.version != self.version) {
            event.add_u64(9, before.map(|old| old.version), Some(self.version))?;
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

    fn created_at(&self) -> u64 {
        todo!()
    }

    fn updated_at(&self) -> u64 {
        todo!()
    }
}
