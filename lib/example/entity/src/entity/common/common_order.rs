use rust_decimal::Decimal;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

use crate::account::symbol::Symbol;
use crate::entity::common::PartyId;
use crate::{OrderGroupRelation, OrderSide, OrderTif, SpotOrderStatus};

#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub struct Cloid([u8; 16]);

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("invalid cloid: {0}")]
pub struct CloidError(pub &'static str);

impl Cloid {
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    pub fn parse(value: &str) -> Result<Self, CloidError> {
        let value = value.strip_prefix("0x").ok_or(CloidError("missing 0x prefix"))?;
        let bytes = value.as_bytes();
        if bytes.len() != 32 {
            return Err(CloidError("expected exactly 32 hexadecimal characters"));
        }
        let mut out = [0; 16];
        for (index, pair) in bytes[2..].chunks_exact(2).enumerate() {
            out[index] = (hex(pair[0])? << 4) | hex(pair[1])?;
        }
        Ok(Self(out))
    }
}

fn hex(value: u8) -> Result<u8, CloidError> {
    match value {
        b'0'..=b'9' => Ok(value - b'0'),
        b'a'..=b'f' => Ok(value - b'a' + 10),
        b'A'..=b'F' => Ok(value - b'A' + 10),
        _ => Err(CloidError("contains a non-hexadecimal character")),
    }
}

impl std::fmt::Display for Cloid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("0x")?;
        for byte in self.0 { write!(f, "{byte:02x}")?; }
        Ok(())
    }
}

impl AsRef<[u8; 16]> for Cloid {
    fn as_ref(&self) -> &[u8; 16] { &self.0 }
}

impl Serialize for Cloid {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: Serializer {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for Cloid {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error> where D: Deserializer<'de> {
        let value = String::deserialize(deserializer)?;
        Self::parse(&value).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod cloid_tests {
    use super::Cloid;

    #[test]
    fn validates_and_round_trips_hyperliquid_text() {
        let text = "0x00000000000000000000000000000001";
        let cloid = Cloid::parse(text).unwrap();
        assert_eq!(cloid.to_string(), text);
        assert_eq!(serde_json::to_string(&cloid).unwrap(), format!("\"{text}\""));
        assert_eq!(serde_json::from_str::<Cloid>(&format!("\"{text}\"")).unwrap(), cloid);
    }

    #[test]
    fn rejects_invalid_length_prefix_and_hex() {
        for text in ["0x01", "1x00000000000000000000000000000001", "0x0000000000000000000000000000000g"] {
            assert!(Cloid::parse(text).is_err(), "accepted {text}");
        }
        assert!(serde_json::from_str::<Cloid>("\"0x01\"").is_err());
    }
}

/// 从订单 Decimal 金额转换为整数资产最小单位时的错误。
#[derive(Debug, Copy, PartialEq, Eq, Error)]
pub enum SpotAmountConversionError {
    #[error("order and market symbols do not match")]
    SymbolMismatch,
    #[error("order amounts must not be negative")]
    InvalidAmount,
    #[error("amount cannot be represented exactly at the asset precision")]
    InexactConversion,
    #[error("arithmetic overflow while deriving spot freeze requirement")]
    ArithmeticOverflow,
    #[error("order must be canceled before deriving cancel release requirement")]
    OrderNotCanceled,
    #[error("amount exceeds the u64 range")]
    AmountOutOfRange,
}

#[derive(Debug, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PriceType {
    Limit,
    Market,
}

#[derive(Debug, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum OrderTrigger {
    #[default]
    None,
    TakeProfit,
    StopLoss,
}

#[derive(Debug, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderBase {
    pub owner: PartyId,

    /// Hyperliquid 原生现货订单 `oid`。
    ///
    /// 字段名保留 `order_id` 以兼容本仓库内实体接口语义，但业务含义等同
    /// Hyperliquid numeric spot `oid`。
    pub order_id: u64,
    /// 订单所属交易对；业务身份以该 ID 为准。
    pub symbol: Symbol,

    /// 买卖方向。
    pub side: OrderSide,
    /// Hyperliquid `p` 字段；market 意图同样保存其激进限价。
    pub limit_px: Decimal,
    /// 以 base asset 计价的可撮合数量。
    pub size: Decimal,
    /// 下单数量。
    pub orig_size: Decimal,
    /// 订单如何执行。
    pub execution: PriceType,
    /// 限价单有效方式；市价单固定按 IOC 执行。
    pub tif: OrderTif,
    /// 订单何时触发。
    pub trigger: OrderTrigger,
    /// TP/SL 触发价格；普通订单必须为空。
    pub trigger_px: Option<Decimal>,
    /// `normalTpsl` 父子关系；历史订单反序列化时默认为独立订单。
    pub group_relation: OrderGroupRelation,
    /// 是否为仓单
    pub is_position_tpsl: bool,
    /// 是否仅允许减少既有敞口。实体保存意图，不在订单内模拟仓位。 perp特有
    pub reduce_only: bool,
    /// 本地生命周期状态。
    pub status: SpotOrderStatus,

    /// 买单累计冻结的 quote 本金。
    pub buy_quote_principal_frozen: Decimal,

    /// 创建买单时快照的 quote 手续费预留费率（基点）。
    pub buy_quote_fee_reserve_bps: u64,

    /// 买单冻结的 quote 手续费预留上限；卖单不使用。
    pub buy_quote_fee_reserve_frozen: Decimal,

    /// 买单成交累计支付的实际成交 quote 本金。
    pub buy_quote_principal_paid: Decimal,

    /// 买单成交已支付的 quote 手续费。
    pub buy_quote_fee_reserve_paid: Decimal,

    /// 买单累计解冻的 quote 本金。
    pub buy_quote_principal_unfrozen: Decimal,
    /// 买单累计解冻的未使用 quote 手续费预留。
    pub buy_quote_fee_reserve_unfrozen: Decimal,

    /// 卖单成交累计支付的 quote 手续费。
    pub sell_quote_fee_paid: Decimal,

    /// 卖单base冻结数。
    pub sell_base_principal_frozen: Decimal,

    /// 卖单累计base解冻数
    pub sell_base_principal_unfrozen: Decimal,

    /// Hyperliquid `cloid`，客户端自定义订单 ID。
    pub cloid: Option<Cloid>,
    /// 订单创建时间，单位为 Unix 纳秒。
    pub created_at: u64,
    /// 订单最后更新时间，单位为 Unix 纳秒。
    pub updated_at: u64,
    /// use case中给的lsn
    pub lsn: u64,
}

// ironstate 的图分析会为携带数据的状态构造一个代表值。
impl Default for OrderBase {
    fn default() -> Self {
        Self {
            owner: PartyId::new("0").expect("valid static party id"),
            order_id: 0,
            symbol: Symbol::new(
                0,
                crate::account::coin::Coin::BTC,
                crate::account::coin::Coin::USDT,
            ),
            side: OrderSide::Buy,
            limit_px: Decimal::ONE,
            size: Decimal::ONE,
            orig_size: Decimal::ONE,
            execution: PriceType::Limit,
            tif: OrderTif::Gtc,
            trigger: OrderTrigger::None,
            trigger_px: None,
            group_relation: OrderGroupRelation::Standalone,
            is_position_tpsl: false,
            reduce_only: false,
            status: SpotOrderStatus::Pending,
            buy_quote_fee_reserve_frozen: Decimal::ZERO,
            buy_quote_fee_reserve_bps: 0,
            buy_quote_fee_reserve_paid: Decimal::ZERO,
            buy_quote_principal_frozen: Decimal::ZERO,
            buy_quote_principal_paid: Decimal::ZERO,
            buy_quote_principal_unfrozen: Decimal::ZERO,
            buy_quote_fee_reserve_unfrozen: Decimal::ZERO,
            sell_quote_fee_paid: Decimal::ZERO,
            sell_base_principal_frozen: Decimal::ZERO,
            sell_base_principal_unfrozen: Decimal::ZERO,
            cloid: None,
            created_at: 0,
            updated_at: 0,
            lsn: 0,
        }
    }
}

impl OrderBase {
    pub fn effective_tif(&self) -> OrderTif {
        match self.execution {
            PriceType::Market => OrderTif::Ioc,
            PriceType::Limit => self.tif,
        }
    }
    pub fn is_trigger(&self) -> bool {
        self.trigger != OrderTrigger::None
    }
    pub fn trigger_role(&self) -> Option<crate::OrderTriggerRole> {
        match self.trigger {
            OrderTrigger::None => None,
            OrderTrigger::TakeProfit => Some(crate::OrderTriggerRole::TakeProfit),
            OrderTrigger::StopLoss => Some(crate::OrderTriggerRole::StopLoss),
        }
    }
    pub fn has_consistent_execution_facts(&self) -> bool {
        let trigger_is_valid = match self.trigger {
            OrderTrigger::None => self.trigger_px.is_none(),
            OrderTrigger::TakeProfit | OrderTrigger::StopLoss => {
                self.trigger_px.is_some_and(|px| px > Decimal::ZERO)
            }
        };
        let group_is_valid = match &self.group_relation {
            OrderGroupRelation::Standalone => {
                !self.is_position_tpsl || self.trigger != OrderTrigger::None
            }
            OrderGroupRelation::NormalTpslParent => {
                !self.is_position_tpsl && self.trigger == OrderTrigger::None
            }
            OrderGroupRelation::NormalTpslChild { .. } => {
                !self.is_position_tpsl && self.trigger != OrderTrigger::None
            }
        };
        trigger_is_valid
            && group_is_valid
            && (self.execution != PriceType::Market || self.limit_px > Decimal::ZERO)
    }
}
