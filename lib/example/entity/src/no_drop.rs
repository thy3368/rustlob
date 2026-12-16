//! 新增 `Entity` 实现时请同步登记，编译期检查实体是否需要析构。
//! 此清单不包含命令、事件、输出、DTO 和普通值对象。

use common_entity::assert_no_drop;

use crate::entity::option::cex;
use crate::entity::perp::{fund, trade};
use crate::entity::{account, common, spot};

assert_no_drop!(account::balance_v2::BalanceV2);
assert_no_drop!(account::balance_ledger_v3::BalanceLedgerV3);
assert_no_drop!(account::spot_account_v2::SpotAccount);
assert_no_drop!(common::scheduled_cancel::ScheduledCancel);

assert_no_drop!(spot::spot_order_v7::SpotOrderV7);
assert_no_drop!(spot::spot_trade_v3::SpotTradeV3);
assert_no_drop!(spot::spot_kline::SpotKline);

assert_no_drop!(trade::perp_order_v3::PerpOrderV3);
assert_no_drop!(trade::perp_trade_v3::PerpTradeV3);
assert_no_drop!(trade::perp_position_v3::PerpPositionV3);
assert_no_drop!(trade::position_v4::PositionV4);
assert_no_drop!(trade::hyperliquid_perp_order::HyperliquidPerpOrder);
assert_no_drop!(trade::hyperliquid_perp_trade::HyperliquidPerpTrade);
assert_no_drop!(fund::user_funding::UserFunding);

assert_no_drop!(cex::cex_option::CexOptionOrder);
assert_no_drop!(cex::cex_option_instrument::CexOptionInstrument);
