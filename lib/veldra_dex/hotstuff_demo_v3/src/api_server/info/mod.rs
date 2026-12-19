#![expect(
    clippy::disallowed_methods,
    clippy::indexing_slicing,
    reason = "网关 JSON 宏内部使用 unwrap，Value 只读索引缺失返回 Null，写入限于已构造的对象"
)]
pub(super) mod account;
pub(super) mod market;
mod order;
mod provider;
use example_core_use_case::{OrderSide, TradeBase};
use example_outbound_adapter::database::State4BuildBlock as State;
pub use provider::HotStuffInfoProvider;
use rust_decimal::Decimal;

fn number(d: Decimal) -> String {
    d.normalize().to_string()
}
fn side(s: OrderSide) -> &'static str {
    if s == OrderSide::Buy { "B" } else { "A" }
}
fn trades(state: &State) -> Vec<&TradeBase> {
    let mut rows: Vec<_> = state
        .user_symbol_trades
        .values()
        .flatten()
        .map(|t| &t.comon_trade)
        .collect();
    rows.sort_unstable_by_key(|t| t.trade_id);
    rows.dedup_by_key(|t| t.trade_id);
    rows
}
