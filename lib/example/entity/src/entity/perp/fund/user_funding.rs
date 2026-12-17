use common_entity::{
    AggregateRole, Entity, EntityError, EntityMutationModel, FinancialClassification,
    FourColorArchetype,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::account::symbol::Symbol;
use crate::entity::common::{FundingRate, PartyId};

/// 资金费结算明细
const USER_FUNDING_ENTITY_TYPE: u8 = 14;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub struct UserFunding {
    /// 本次用户资金费事实的稳定标识
    funding_id: u64,
    /// 用户
    party_id: PartyId,

    /// 交易对（BTC/ETH…）
    coin: Symbol,

    /// 账户视角资金费（原始值，正=收，负=付）
    /// Hyperliquid 原生口径：负值=你付钱
    usdc: Decimal,

    /// 结算时仓位大小（带符号，正多负空）
    szi: Decimal,

    /// 本次小时费率（小数，如 0.0000125 = 0.00125%）
    funding_rate: Decimal,

    /// 该周期采样点数（部分 SDK 可能不返回）
    n_samples: Option<u32>,
    state: UserFundingState,
    version: u64,

    /// 资金费事实创建时间，单位为 Unix 毫秒
    created_at: u64,
    /// 资金费事实最后更新时间，单位为 Unix 毫秒
    updated_at: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum UserFundingState {
    Pending,
    Settled,
}
impl UserFundingState {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Settled => "settled",
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserFundingEvent {
    Settle { settled_at: u64, lsn: u64 },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserFundingOutput {
    BalanceImpact {
        party_id: PartyId,
        quote_coin_idx: u64,
        signed_usdc_delta: Decimal,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum UserFundingError {
    #[error("replay projection failed: {0}")]
    Replay(#[from] EntityError),
    #[error("user funding is already settled")]
    AlreadySettled,
    #[error("settlement time must not precede creation time")]
    InvalidSettlementTime,
    #[error("user funding version overflow")]
    VersionOverflow,
    #[error("incoming lsn {incoming_lsn} is older than current lsn {current_lsn}")]
    StaleLsn { incoming_lsn: u64, current_lsn: u64 },
}

impl UserFunding {
    /// 装配已经校验并计算完成的用户资金费事实。
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        funding_id: u64,
        party_id: PartyId,
        coin: Symbol,
        usdc: Decimal,
        szi: Decimal,
        funding_rate: FundingRate,
        n_samples: Option<u32>,
        created_at: u64,
        lsn: u64,
    ) -> Self {
        let funding_rate = funding_rate.value();
        Self {
            funding_id,
            party_id,
            coin,
            usdc,
            szi,
            funding_rate,
            n_samples,
            state: UserFundingState::Pending,
            version: lsn,
            created_at,
            updated_at: created_at,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn restore_settled(
        funding_id: u64,
        party_id: PartyId,
        coin: Symbol,
        usdc: Decimal,
        szi: Decimal,
        funding_rate: FundingRate,
        n_samples: Option<u32>,
        created_at: u64,
        settled_at: u64,
        version: u64,
    ) -> Self {
        Self {
            funding_id,
            party_id,
            coin,
            usdc,
            szi,
            funding_rate: funding_rate.value(),
            n_samples,
            state: UserFundingState::Settled,
            version,
            created_at,
            updated_at: settled_at,
        }
    }

    pub fn funding_id(&self) -> u64 {
        self.funding_id
    }

    pub fn coin(&self) -> Symbol {
        self.coin
    }
    pub fn party_id(&self) -> &PartyId {
        &self.party_id
    }
    pub fn state(&self) -> UserFundingState {
        self.state
    }
    pub fn version(&self) -> u64 {
        self.version
    }
    pub fn created_at(&self) -> u64 {
        self.created_at
    }
    pub fn updated_at(&self) -> u64 {
        self.updated_at
    }

    pub fn usdc(&self) -> Decimal {
        self.usdc
    }

    pub fn signed_size(&self) -> Decimal {
        self.szi
    }

    pub fn funding_rate(&self) -> Decimal {
        self.funding_rate
    }
}

impl UserFunding {
    fn transition_working(
        &mut self,
        lsn: u64,
        logical_ts: u64,
        event: UserFundingEvent,
    ) -> Result<(UserFundingState, UserFundingOutput), UserFundingError> {
        let UserFundingEvent::Settle { .. } = event;
        let settled_at = logical_ts;
        if lsn < self.version {
            return Err(UserFundingError::StaleLsn {
                incoming_lsn: lsn,
                current_lsn: self.version,
            });
        }
        if self.state == UserFundingState::Settled {
            return Err(UserFundingError::AlreadySettled);
        }
        if settled_at < self.created_at {
            return Err(UserFundingError::InvalidSettlementTime);
        }
        let output = UserFundingOutput::BalanceImpact {
            party_id: self.party_id.clone(),
            quote_coin_idx: u64::from(self.coin.quote.index()),
            signed_usdc_delta: self.usdc,
        };
        self.state = UserFundingState::Settled;
        self.version = lsn;
        self.updated_at = settled_at;
        Ok((self.state, output))
    }
}

impl common_entity::fsm_v3::FsmKernel for UserFunding {
    const MAX_FIELD_CHANGES: usize = Self::FIELD_COUNT as usize;
    fn write_changes(
        &self,
        after: &Self,
        event: &mut common_entity::ReplayableDomainEventV7<&common_entity::Bump>,
    ) -> Result<(), common_entity::ReplayErrorV7> {
        after.write_fields(Some(self), event)
    }

    type Command = UserFundingEvent;
    type Error = UserFundingError;

    fn derive_transition_into_unchecked(
        &self,
        metadata: &common_entity::LogEntryMetadata,
        event: Self::Command,
        after: &mut Self,
    ) -> Result<(), Self::Error> {
        let lsn = metadata.lsn();
        let logical_ts = metadata.logical_ts();
        after.clone_from(self);
        after.transition_working(lsn, logical_ts, event)?;
        Ok(())
    }

    fn event_type(command: &Self::Command) -> u8 {
        1
    }
}

impl UserFunding {
    pub const FIELD_COUNT: u16 = 11;
    fn write_fields(
        &self,
        before: Option<&Self>,
        event: &mut common_entity::ReplayableDomainEventV7<&common_entity::Bump>,
    ) -> Result<(), common_entity::ReplayErrorV7> {
        if before.is_none_or(|old| old.funding_id != self.funding_id) {
            event.add_u64(1, before.map(|old| old.funding_id), Some(self.funding_id))?;
        }
        if before.is_none_or(|old| old.party_id != self.party_id) {
            event.add_str(
                2,
                before.map(|old| old.party_id.as_str()),
                Some(self.party_id.as_str()),
            )?;
        }
        if before.is_none_or(|old| old.coin != self.coin) {
            event.add_u32(3, before.map(|old| old.coin.id()), Some(self.coin.id()))?;
        }
        if before.is_none_or(|old| old.usdc != self.usdc) {
            event.add_u128(
                4,
                before.map(|old| u128::from_le_bytes(old.usdc.serialize())),
                Some(u128::from_le_bytes(self.usdc.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.szi != self.szi) {
            event.add_u128(
                5,
                before.map(|old| u128::from_le_bytes(old.szi.serialize())),
                Some(u128::from_le_bytes(self.szi.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.funding_rate != self.funding_rate) {
            event.add_u128(
                6,
                before.map(|old| u128::from_le_bytes(old.funding_rate.serialize())),
                Some(u128::from_le_bytes(self.funding_rate.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.n_samples != self.n_samples) {
            event.add_u32(7, before.and_then(|old| old.n_samples), self.n_samples)?;
        }
        if before.is_none_or(|old| old.state != self.state) {
            event.add_u32(
                8,
                before.map(|old| old.state as u32),
                Some(self.state as u32),
            )?;
        }
        if before.is_none_or(|old| old.version != self.version) {
            event.add_u64(9, before.map(|old| old.version), Some(self.version))?;
        }
        if before.is_none_or(|old| old.created_at != self.created_at) {
            event.add_u64(10, before.map(|old| old.created_at), Some(self.created_at))?;
        }
        if before.is_none_or(|old| old.updated_at != self.updated_at) {
            event.add_u64(11, before.map(|old| old.updated_at), Some(self.updated_at))?;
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

impl UserFunding {
    pub fn partition(&self) -> u8 {
        (self.funding_id % 256) as u8
    }
}

impl Entity for UserFunding {
    fn entity_id(&self) -> u64 {
        self.funding_id
    }

    fn is_derived() -> bool {
        false
    }

    fn entity_type() -> u8
    where
        Self: Sized,
    {
        USER_FUNDING_ENTITY_TYPE
    }

    fn lsn(&self) -> u64 {
        self.version
    }

    fn four_color_archetype() -> FourColorArchetype {
        FourColorArchetype::MomentInterval
    }

    fn mutation_model() -> EntityMutationModel {
        EntityMutationModel::VersionedMutable
    }

    fn aggregate_role() -> AggregateRole {
        AggregateRole::AggregateRoot
    }

    fn financial_classification() -> FinancialClassification {
        FinancialClassification::BusinessVoucher
    }

    fn owner_id(&self) -> common_entity::PartyId {
        self.party_id
    }

    fn op_id(&self) -> common_entity::PartyId {
        self.owner_id()
    }

    fn created_at(&self) -> u64 {
        todo!()
    }

    fn updated_at(&self) -> u64 {
        todo!()
    }
}

impl From<common_entity::ReplayErrorV7> for UserFundingError {
    fn from(e: common_entity::ReplayErrorV7) -> Self {
        common_entity::EntityError::from(e).into()
    }
}
