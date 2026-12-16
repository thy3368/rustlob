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
