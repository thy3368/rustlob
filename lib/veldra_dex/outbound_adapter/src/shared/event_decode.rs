use common_entity::ReplayableDomainEventViewV7;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;

/// MySQL 账户列只接受可无损表示的非负整数。
pub(crate) fn quote_amount(
    event: &ReplayableDomainEventViewV7<'_>,
    id: u16,
) -> Result<Option<u64>, common_entity::ReplayErrorV7> {
    if event.field(id).is_none() {
        return Ok(None);
    }
    let value = Decimal::deserialize(event.required_u128_field(id)?.to_le_bytes());
    value
        .to_u64()
        .filter(|v| Decimal::from(*v) == value)
        .map(Some)
        .ok_or(common_entity::ReplayErrorV7::InvalidValue)
}

#[cfg(test)]
mod tests {
    use common_entity::{Bump, ReplayableDomainEventV7 as Event};
    use example_core_use_case::BalanceV2;

    use super::*;
    #[test]
    fn sparse_balance_replay_preserves_missing_fields_and_rejects_lossy_conversion()
    -> Result<(), common_entity::ReplayErrorV7> {
        let arena = Bump::new();
        let mut event = Event::slot(&arena, 1);
        for (value, expected) in [
            (Decimal::ZERO, Some(0)),
            (Decimal::from(42), Some(42)),
            (Decimal::new(425, 1), None),
            (Decimal::NEGATIVE_ONE, None),
        ] {
            event.clear_fields();
            event.add_u128(
                BalanceV2::AVAILABLE_FIELD,
                None,
                Some(u128::from_le_bytes(value.serialize())),
            )?;
            let bytes = event.encode()?;
            let view = Event::view(&bytes)?;
            assert_eq!(quote_amount(&view, BalanceV2::FROZEN_FIELD)?, None);
            let actual = quote_amount(&view, BalanceV2::AVAILABLE_FIELD);
            if let Some(value) = expected {
                assert_eq!(actual?, Some(value))
            } else {
                assert!(actual.is_err())
            }
        }
        Ok(())
    }
}
