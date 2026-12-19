pub mod identifiers;
pub use common_entity::{PartyId, PartyIdError};
pub use identifiers::OrderId;

pub mod common_order;
pub use common_entity::{Cloid, CloidError};
pub use common_order::{OrderBase, OrderTrigger, PriceType};
pub mod common_trade;
pub mod decimal_value;
pub mod order_primitives;
pub mod price;

pub mod scheduled_cancel;

pub use decimal_value::{DecimalValueError, FundingRate, FundingRate2};

/// 合约、资产及外部流水标识，最多 128 字节。超长输入由构造边界拒绝。
pub type InlineId = arrayvec::ArrayString<128>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_id_preserves_utf8_and_rejects_overflow() {
        let text = format!("{}ab", "界".repeat(42));
        let id: InlineId = text.parse().unwrap();
        assert_eq!(id.as_str(), text);
        assert_eq!(
            serde_json::to_string(&id).unwrap(),
            serde_json::to_string(&text).unwrap()
        );
        let too_long = text + "c";
        assert!(too_long.parse::<InlineId>().is_err());
        assert!(serde_json::from_value::<InlineId>(serde_json::json!(too_long)).is_err());
    }

    #[test]
    fn numeric_party_matches_decimal_text() {
        for value in [0, 10, 12345, u64::MAX] {
            assert_eq!(
                PartyId::from(value),
                PartyId::new(&value.to_string()).unwrap()
            );
        }
    }
}
