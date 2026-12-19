//! 业务值到 V7 基本类型的编码，与实体回放约定一致。
use crate::account::coin::Coin;
use crate::account::symbol::Symbol;
use crate::common::order_primitives::OrderGroupRelation;

pub(crate) fn decimal(value: &rust_decimal::Decimal) -> u128 {
    u128::from_le_bytes(value.serialize())
}

pub(crate) fn symbol(value: &Symbol) -> u32 {
    value.id()
}
pub(crate) fn coin(value: &Coin) -> u32 {
    value.index()
}
pub(crate) fn cloid(value: &common_entity::Cloid) -> &[u8] {
    value.as_bytes()
}

pub(crate) fn relation(value: &OrderGroupRelation) -> u128 {
    match *value {
        OrderGroupRelation::Standalone => 0,
        OrderGroupRelation::NormalTpslParent => 1,
        OrderGroupRelation::NormalTpslChild { parent_order_id } => u128::from(parent_order_id) + 2,
    }
}
