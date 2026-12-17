use base_types_v2::Symbol;
use common_entity::{Entity, EntityMutationModel, FourColorArchetype};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

const SPOT_KLINE_ENTITY_TYPE: u8 = 6;

/// 由历史现货成交事实派生出的固定周期 K 线读模型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpotKline {
    pub id: u64,
    pub symbol: Symbol,
    pub interval_ns: u64,
    pub open_time_ns: u64,
    pub close_time_ns: u64,
    pub open_price: Decimal,
    pub high_price: Decimal,
    pub low_price: Decimal,
    pub close_price: Decimal,
    pub volume_base: Decimal,
    pub volume_quote: Decimal,
    pub trade_count: u64,
    pub first_trade_id: u64,
    pub last_trade_id: u64,
}

impl SpotKline {
    /// 从已校验的聚合事实构造完整周期快照。
    #[expect(
        clippy::too_many_arguments,
        reason = "K 线需要完整保留 OHLCV 与来源成交事实"
    )]
    pub fn new(
        symbol: Symbol,
        interval_ns: u64,
        open_time_ns: u64,
        close_time_ns: u64,
        open_price: Decimal,
        high_price: Decimal,
        low_price: Decimal,
        close_price: Decimal,
        volume_base: Decimal,
        volume_quote: Decimal,
        trade_count: u64,
        first_trade_id: u64,
        last_trade_id: u64,
    ) -> Self {
        let id = crate::support::derived_entity_id(
            SPOT_KLINE_ENTITY_TYPE,
            &[
                &symbol.id().to_le_bytes(),
                &interval_ns.to_le_bytes(),
                &open_time_ns.to_le_bytes(),
            ],
        );
        Self {
            id,
            symbol,
            interval_ns,
            open_time_ns,
            close_time_ns,
            open_price,
            high_price,
            low_price,
            close_price,
            volume_base,
            volume_quote,
            trade_count,
            first_trade_id,
            last_trade_id,
        }
    }
}

impl SpotKline {
    pub const FIELD_COUNT: u16 = 14;
    fn write_fields(
        &self,
        before: Option<&Self>,
        event: &mut common_entity::ReplayableDomainEventV7<&common_entity::Bump>,
    ) -> Result<(), common_entity::ReplayErrorV7> {
        if before.is_none_or(|old| old.id != self.id) {
            event.add_u64(1, before.map(|old| old.id), Some(self.id))?;
        }
        if before.is_none_or(|old| old.symbol != self.symbol) {
            event.add_u32(2, before.map(|old| old.symbol.id()), Some(self.symbol.id()))?;
        }
        if before.is_none_or(|old| old.interval_ns != self.interval_ns) {
            event.add_u64(3, before.map(|old| old.interval_ns), Some(self.interval_ns))?;
        }
        if before.is_none_or(|old| old.open_time_ns != self.open_time_ns) {
            event.add_u64(
                4,
                before.map(|old| old.open_time_ns),
                Some(self.open_time_ns),
            )?;
        }
        if before.is_none_or(|old| old.close_time_ns != self.close_time_ns) {
            event.add_u64(
                5,
                before.map(|old| old.close_time_ns),
                Some(self.close_time_ns),
            )?;
        }
        if before.is_none_or(|old| old.open_price != self.open_price) {
            event.add_u128(
                6,
                before.map(|old| u128::from_le_bytes(old.open_price.serialize())),
                Some(u128::from_le_bytes(self.open_price.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.high_price != self.high_price) {
            event.add_u128(
                7,
                before.map(|old| u128::from_le_bytes(old.high_price.serialize())),
                Some(u128::from_le_bytes(self.high_price.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.low_price != self.low_price) {
            event.add_u128(
                8,
                before.map(|old| u128::from_le_bytes(old.low_price.serialize())),
                Some(u128::from_le_bytes(self.low_price.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.close_price != self.close_price) {
            event.add_u128(
                9,
                before.map(|old| u128::from_le_bytes(old.close_price.serialize())),
                Some(u128::from_le_bytes(self.close_price.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.volume_base != self.volume_base) {
            event.add_u128(
                10,
                before.map(|old| u128::from_le_bytes(old.volume_base.serialize())),
                Some(u128::from_le_bytes(self.volume_base.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.volume_quote != self.volume_quote) {
            event.add_u128(
                11,
                before.map(|old| u128::from_le_bytes(old.volume_quote.serialize())),
                Some(u128::from_le_bytes(self.volume_quote.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.trade_count != self.trade_count) {
            event.add_u64(
                12,
                before.map(|old| old.trade_count),
                Some(self.trade_count),
            )?;
        }
        if before.is_none_or(|old| old.first_trade_id != self.first_trade_id) {
            event.add_u64(
                13,
                before.map(|old| old.first_trade_id),
                Some(self.first_trade_id),
            )?;
        }
        if before.is_none_or(|old| old.last_trade_id != self.last_trade_id) {
            event.add_u64(
                14,
                before.map(|old| old.last_trade_id),
                Some(self.last_trade_id),
            )?;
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

impl Entity for SpotKline {
    fn entity_id(&self) -> u64 {
        self.id
    }
    fn is_derived() -> bool {
        true
    }
    fn entity_type() -> u8 {
        SPOT_KLINE_ENTITY_TYPE
    }
    fn four_color_archetype() -> FourColorArchetype {
        FourColorArchetype::MomentInterval
    }
    fn mutation_model() -> EntityMutationModel {
        EntityMutationModel::AppendOnlyRecord
    }
    fn lsn(&self) -> u64 {
        1
    }

    fn owner_id(&self) -> common_entity::PartyId {
        common_entity::PartyId::default()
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

impl SpotKline {
    pub fn partition(&self) -> u8 {
        self.symbol.id() as u8
    }
}

#[cfg(test)]
mod tests {
    use base_types_v2::Coin;
    use common_entity::Entity;

    use super::*;

    fn kline() -> SpotKline {
        SpotKline::new(
            Symbol::new(10_001, Coin::BTC, Coin::USDT),
            60,
            120,
            179,
            Decimal::new(1005, 1),
            Decimal::new(1105, 1),
            Decimal::new(905, 1),
            Decimal::new(1055, 1),
            Decimal::new(55, 1),
            Decimal::new(52025, 2),
            3,
            1,
            3,
        )
    }

    #[test]
    fn structured_identity_replay_and_partition_are_stable() {
        let kline = kline();
        assert_eq!(kline.entity_id(), self::kline().entity_id());
        assert_eq!(kline.partition(), 10_001_u32 as u8);
        let metadata =
            common_entity::LogEntryMetadata::new(0, 0, 1, 1, 0, common_entity::PartyId::default());
        let arena = common_entity::Bump::new();
        let event = kline.create_event(&arena, &metadata).unwrap();
        let encoded = event.encode().unwrap();
        let view = common_entity::ReplayableDomainEventV7::view(&encoded).unwrap();
        assert_eq!(
            Decimal::deserialize(view.required_u128_field(11).unwrap().to_le_bytes()),
            kline.volume_quote
        );
        assert_eq!(view.required_u64_field(4).unwrap(), 120);
    }

    #[test]
    fn metadata_separates_derivation_from_the_mutation_model() {
        assert!(SpotKline::is_derived());
        assert_eq!(
            SpotKline::mutation_model(),
            EntityMutationModel::AppendOnlyRecord
        );
    }
}
