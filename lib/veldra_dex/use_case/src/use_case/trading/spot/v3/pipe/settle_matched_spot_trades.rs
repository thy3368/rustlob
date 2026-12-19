use std::collections::BTreeMap;

use common_entity::fsm_v4::FsmV4;
use common_entity::{
    CreatedEntityEvent, Entity, LogEntrySequencer, ReplayableDomainEventV7,
    ReplayableEntityChanged, UpdatedEntityEvents,
};
use example_core_entity::spot::{SpotTradeV3, SpotTradeV3Command};
use example_core_entity::{BalanceV2, BalanceV2Command, OrderSide, PartyId};
use rust_decimal::Decimal;

use super::match_spot_order::MatchSpotOrderPipeChanges;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettleMatchedSpotTradesInput {
    pub lsn: u64,
    pub logical_ts: u64,
    pub topic: u8,
    pub partition: u8,
}

#[derive(serde::Serialize, Debug, Clone, PartialEq, Eq)]
pub struct SettleTradesPipeChanges<'a> {
    pub settled_trades: bumpalo::collections::Vec<'a, CreatedEntityEvent<'a, SpotTradeV3, 2>>,
    pub updated_balances: bumpalo::collections::Vec<'a, UpdatedEntityEvents<'a, BalanceV2>>,
}

impl<'a> ReplayableEntityChanged for SettleTradesPipeChanges<'a> {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEventV7<&common_entity::Bump>> {
        self.settled_trades
            .iter()
            .flat_map(ReplayableEntityChanged::replayable_events)
            .chain(
                self.updated_balances
                    .iter()
                    .flat_map(ReplayableEntityChanged::replayable_events),
            )
            .collect()
    }
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct SettleMatchedSpotTradesError(pub String);

/// 从指定 `command_index` 起结算同一 pipeline 产生的可信撮合结果。
///
/// 结算负责派生并聚合余额变化；成交与余额的不变量由各自实体 FSM 校验。
pub(crate) fn settle_matched_spot_trades_from<'a>(
    arena: &'a common_entity::Bump,
    matched: &MatchSpotOrderPipeChanges<'a>,
    quote_balances: &BTreeMap<PartyId, BalanceV2>,
    base_balances: &BTreeMap<PartyId, BalanceV2>,
    input: SettleMatchedSpotTradesInput,
    command_index_start: u32,
) -> Result<SettleTradesPipeChanges<'a>, SettleMatchedSpotTradesError> {
    let trades = match matched {
        MatchSpotOrderPipeChanges::Resting | MatchSpotOrderPipeChanges::Rejected { .. } => {
            return Ok(empty_changes(arena));
        }
        MatchSpotOrderPipeChanges::PartiallyFilled { trades, .. }
        | MatchSpotOrderPipeChanges::Filled { trades, .. }
        | MatchSpotOrderPipeChanges::CanceledAfterPartialFill { trades, .. } => trades.as_slice(),
    };
    if trades.is_empty() {
        return Ok(empty_changes(arena));
    }

    let mut balance_changes = BTreeMap::<u64, (BalanceV2, BalanceV2Command)>::new();
    for created in trades {
        let trade = created.after();
        let facts = &trade.comon_trade;
        let (buyer, seller) = match facts.taker_side {
            OrderSide::Buy => (&facts.taker_party, &facts.maker_party),
            OrderSide::Sell => (&facts.maker_party, &facts.taker_party),
        };
        if buyer == seller {
            return Err(error(format!(
                "trade {} has the same participant",
                facts.trade_id
            )));
        }
        let (buyer_base, buyer_quote) =
            balances_for(buyer, quote_balances, base_balances, facts.trade_id)?;
        let (seller_base, seller_quote) =
            balances_for(seller, quote_balances, base_balances, facts.trade_id)?;
        let amounts = trade.settlement_amounts().map_err(|cause| {
            error(format!(
                "invalid settlement amounts for trade {}: {cause}",
                facts.trade_id
            ))
        })?;

        aggregate(
            &mut balance_changes,
            buyer_quote,
            BalanceV2Command::DebitFrozen {
                amount: amounts.buyer_quote_payment,
            },
        )?;
        aggregate(
            &mut balance_changes,
            buyer_base,
            BalanceV2Command::CreditAvailable {
                amount: amounts.base_amount,
            },
        )?;
        aggregate(
            &mut balance_changes,
            seller_base,
            BalanceV2Command::DebitFrozen {
                amount: amounts.base_amount,
            },
        )?;
        if amounts.seller_quote_receipt > Decimal::ZERO {
            aggregate(
                &mut balance_changes,
                seller_quote,
                BalanceV2Command::CreditAvailable {
                    amount: amounts.seller_quote_receipt,
                },
            )?;
        }
    }

    let settled_trades = transition_trades(arena, trades, input, command_index_start)?;
    let updated_balances = transition_balances(
        arena,
        balance_changes,
        settled_trades.len(),
        input,
        command_index_start,
    )?;
    Ok(SettleTradesPipeChanges {
        settled_trades,
        updated_balances,
    })
}

fn empty_changes<'a>(arena: &'a common_entity::Bump) -> SettleTradesPipeChanges<'a> {
    SettleTradesPipeChanges {
        settled_trades: bumpalo::collections::Vec::new_in(arena),
        updated_balances: bumpalo::collections::Vec::new_in(arena),
    }
}

fn balances_for<'a>(
    party: &PartyId,
    quote_balances: &'a BTreeMap<PartyId, BalanceV2>,
    base_balances: &'a BTreeMap<PartyId, BalanceV2>,
    trade_id: u64,
) -> Result<(&'a BalanceV2, &'a BalanceV2), SettleMatchedSpotTradesError> {
    let base = base_balances
        .get(party)
        .ok_or_else(|| error(format!("missing base balance for trade {trade_id}")))?;
    let quote = quote_balances
        .get(party)
        .ok_or_else(|| error(format!("missing quote balance for trade {trade_id}")))?;
    Ok((base, quote))
}

fn aggregate(
    changes: &mut BTreeMap<u64, (BalanceV2, BalanceV2Command)>,
    balance: &BalanceV2,
    command: BalanceV2Command,
) -> Result<(), SettleMatchedSpotTradesError> {
    let balance_id = balance.entity_id();
    match changes.get_mut(&balance_id) {
        Some((planned_balance, planned_command)) => {
            if *planned_balance != *balance {
                return Err(error(format!(
                    "conflicting snapshot or role for balance {balance_id}"
                )));
            }
            let (planned_amount, amount) = match (planned_command, command) {
                (
                    BalanceV2Command::DebitFrozen { amount: planned },
                    BalanceV2Command::DebitFrozen { amount },
                )
                | (
                    BalanceV2Command::CreditAvailable { amount: planned },
                    BalanceV2Command::CreditAvailable { amount },
                ) => (planned, amount),
                _ => {
                    return Err(error(format!(
                        "conflicting snapshot or role for balance {balance_id}"
                    )));
                }
            };
            *planned_amount = planned_amount
                .checked_add(amount)
                .ok_or_else(|| error(format!("amount overflow for balance {balance_id}")))?;
        }
        None => {
            changes.insert(balance_id, (balance.clone(), command));
        }
    }
    Ok(())
}

fn transition_trades<'a>(
    arena: &'a common_entity::Bump,
    trades: &[CreatedEntityEvent<'a, SpotTradeV3>],
    input: SettleMatchedSpotTradesInput,
    command_index_start: u32,
) -> Result<
    bumpalo::collections::Vec<'a, CreatedEntityEvent<'a, SpotTradeV3, 2>>,
    SettleMatchedSpotTradesError,
> {
    let mut output = bumpalo::collections::Vec::with_capacity_in(trades.len(), arena);
    for (index, created) in trades.iter().enumerate() {
        let increment = u32::try_from(index).map_err(|_| error("event position overflow"))?;
        let command_index = command_index_start
            .checked_add(increment)
            .ok_or_else(|| error("event position overflow"))?;
        let trade = created.after();
        let command = LogEntrySequencer::from_metadata_with_topic_at(
            input.topic,
            input.partition,
            input.lsn,
            command_index,
            input.logical_ts,
            0,
            trade.comon_trade.taker_party,
            SpotTradeV3Command::Settle,
        );
        let (after, event) = trade
            .transition(command, arena)
            .map_err(|cause| error(format!("trade transition failed: {cause}")))?;
        let [creation] = created.events();
        output.push(CreatedEntityEvent::new(after, [creation.clone(), event]));
    }
    Ok(output)
}

fn transition_balances<'a>(
    arena: &'a common_entity::Bump,
    changes: BTreeMap<u64, (BalanceV2, BalanceV2Command)>,
    trade_count: usize,
    input: SettleMatchedSpotTradesInput,
    command_index_start: u32,
) -> Result<
    bumpalo::collections::Vec<'a, UpdatedEntityEvents<'a, BalanceV2>>,
    SettleMatchedSpotTradesError,
> {
    let mut output = bumpalo::collections::Vec::with_capacity_in(changes.len(), arena);
    for (offset, (balance, command)) in changes.into_values().enumerate() {
        let index = trade_count
            .checked_add(offset)
            .ok_or_else(|| error("event position overflow"))?;
        let increment = u32::try_from(index).map_err(|_| error("event position overflow"))?;
        let command_index = command_index_start
            .checked_add(increment)
            .ok_or_else(|| error("event position overflow"))?;
        let command = LogEntrySequencer::from_metadata_with_topic_at(
            input.topic,
            input.partition,
            input.lsn,
            command_index,
            input.logical_ts,
            0,
            *balance.party_id(),
            command,
        );
        let (after, event) = balance
            .transition(command, arena)
            .map_err(|cause| error(format!("balance transition failed: {cause}")))?;
        output.push(UpdatedEntityEvents::new(after, [event]));
    }
    Ok(output)
}

fn error(message: impl Into<String>) -> SettleMatchedSpotTradesError {
    SettleMatchedSpotTradesError(message.into())
}

#[cfg(test)]
mod tests {
    use example_core_entity::account::coin::Coin;
    use example_core_entity::account::symbol::Symbol;
    use example_core_entity::common::{OrderBase, PriceType};
    use example_core_entity::spot::SpotTradeSettlementStatus;
    use example_core_entity::{OrderSide, OrderTif, SpotOrderStatus, SpotOrderV7};

    use super::*;
    use crate::pipe::match_spot_order::{MatchSpotOrderInput, match_spot_order_from};

    const MATCH_LSN: u64 = 2;
    const LOGICAL_TS: u64 = 20;

    fn symbol() -> Symbol {
        Symbol::new(1, Coin::BTC, Coin::USDT)
    }

    fn order(
        owner: &str,
        order_id: u64,
        _account_id: u64,
        side: OrderSide,
        price: i64,
        size: i64,
        tif: OrderTif,
    ) -> SpotOrderV7 {
        let size = Decimal::from(size);
        let limit_px = Decimal::from(price);
        SpotOrderV7::from_record(OrderBase {
            owner: PartyId::new(owner).unwrap(),
            order_id,
            symbol: symbol(),
            side,
            limit_px,
            size,
            orig_size: size,
            execution: PriceType::Limit,
            tif,
            status: SpotOrderStatus::Open,
            buy_quote_principal_frozen: if side == OrderSide::Buy {
                limit_px * size
            } else {
                Decimal::ZERO
            },
            sell_base_principal_frozen: if side == OrderSide::Sell {
                size
            } else {
                Decimal::ZERO
            },
            lsn: 1,
            ..OrderBase::default()
        })
        .expect("测试订单应有效")
    }

    fn matched<'a>(
        arena: &'a common_entity::Bump,
        taker: &SpotOrderV7,
        makers: &[SpotOrderV7],
    ) -> MatchSpotOrderPipeChanges<'a> {
        match_spot_order_from(
            arena,
            taker,
            makers,
            MatchSpotOrderInput {
                lsn: MATCH_LSN,
                logical_ts: LOGICAL_TS,
                topic: 1,
                partition: 2,
                trade_id_start: 100,
                maker_fee_bps: 0,
                taker_fee_bps: 0,
            },
            0,
        )
        .expect("撮合应成功")
    }

    fn balances(
        parties: &[(&str, u64, i64, i64)],
    ) -> (BTreeMap<PartyId, BalanceV2>, BTreeMap<PartyId, BalanceV2>) {
        let mut quote = BTreeMap::new();
        let mut base = BTreeMap::new();
        for (party, account_id, quote_frozen, base_frozen) in parties {
            let party = PartyId::new(party).unwrap();
            quote.insert(
                party.clone(),
                BalanceV2::new(
                    party.clone(),
                    *account_id,
                    u64::from(Coin::USDT.index()),
                    0,
                    *quote_frozen,
                    1,
                    1,
                ),
            );
            base.insert(
                party.clone(),
                BalanceV2::new(
                    party,
                    *account_id,
                    u64::from(Coin::BTC.index()),
                    0,
                    *base_frozen,
                    1,
                    1,
                ),
            );
        }
        (quote, base)
    }

    fn settle<'a>(
        arena: &'a common_entity::Bump,
        matched: &MatchSpotOrderPipeChanges<'a>,
        quote: &BTreeMap<PartyId, BalanceV2>,
        base: &BTreeMap<PartyId, BalanceV2>,
        command_index_start: u32,
    ) -> Result<SettleTradesPipeChanges<'a>, SettleMatchedSpotTradesError> {
        settle_matched_spot_trades_from(
            arena,
            matched,
            quote,
            base,
            SettleMatchedSpotTradesInput {
                lsn: MATCH_LSN,
                logical_ts: LOGICAL_TS + 1,
                topic: 1,
                partition: 2,
            },
            command_index_start,
        )
    }

    #[test]
    fn settles_real_match_with_stable_event_order() {
        let arena = &common_entity::Bump::new();
        let taker = order("buyer", 1, 11, OrderSide::Buy, 100, 1, OrderTif::Gtc);
        let maker = order("seller", 2, 22, OrderSide::Sell, 100, 1, OrderTif::Gtc);
        let matched = matched(arena, &taker, &[maker]);
        let (quote, base) = balances(&[("buyer", 11, 100, 0), ("seller", 22, 0, 1)]);

        let changes = settle(arena, &matched, &quote, &base, 3).expect("结算应成功");

        assert_eq!(changes.settled_trades.len(), 1);
        assert_eq!(changes.updated_balances.len(), 4);
        assert_eq!(
            changes.settled_trades[0].after().settlement_status,
            SpotTradeSettlementStatus::Settled
        );
        let positions: Vec<_> = changes
            .replayable_events()
            .into_iter()
            .map(|event| event.command_index)
            .collect();
        assert_eq!(positions, vec![2, 3, 4, 5, 6, 7]);
    }

    #[test]
    fn aggregates_shared_buyer_balances_across_makers() {
        let arena = &common_entity::Bump::new();
        let taker = order("buyer", 1, 11, OrderSide::Buy, 100, 2, OrderTif::Gtc);
        let makers = [
            order("seller-a", 2, 22, OrderSide::Sell, 100, 1, OrderTif::Gtc),
            order("seller-b", 3, 33, OrderSide::Sell, 100, 1, OrderTif::Gtc),
        ];
        let matched = matched(arena, &taker, &makers);
        let (quote, base) = balances(&[
            ("buyer", 11, 200, 0),
            ("seller-a", 22, 0, 1),
            ("seller-b", 33, 0, 1),
        ]);

        let changes = settle(arena, &matched, &quote, &base, 5).expect("结算应成功");

        assert_eq!(changes.settled_trades.len(), 2);
        assert_eq!(changes.updated_balances.len(), 6);
        let buyer_quote = changes
            .updated_balances
            .iter()
            .find(|change| change.after().account_id() == 11 && change.after().is_coin(0))
            .expect("应包含买方 quote 余额");
        assert_eq!(buyer_quote.after().frozen(), Decimal::ZERO);
    }

    #[test]
    fn non_trade_match_results_produce_no_changes() {
        let arena = &common_entity::Bump::new();
        let taker = order("buyer", 1, 11, OrderSide::Buy, 99, 1, OrderTif::Gtc);
        let maker = order("seller", 2, 22, OrderSide::Sell, 100, 1, OrderTif::Gtc);
        let resting = matched(arena, &taker, &[maker]);
        let (quote, base) = balances(&[]);
        assert_eq!(
            settle(arena, &resting, &quote, &base, 1).unwrap(),
            empty_changes(arena)
        );

        let alo = order("buyer", 3, 11, OrderSide::Buy, 100, 1, OrderTif::Alo);
        let maker = order("seller", 4, 22, OrderSide::Sell, 100, 1, OrderTif::Gtc);
        let rejected = matched(arena, &alo, &[maker]);
        assert_eq!(
            settle(arena, &rejected, &quote, &base, 1).unwrap(),
            empty_changes(arena)
        );
    }

    #[test]
    fn rejects_missing_balance_and_same_participant() {
        let arena = &common_entity::Bump::new();
        let taker = order("buyer", 1, 11, OrderSide::Buy, 100, 1, OrderTif::Gtc);
        let maker = order("seller", 2, 22, OrderSide::Sell, 100, 1, OrderTif::Gtc);
        let match_result = matched(arena, &taker, &[maker]);
        let (quote, base) = balances(&[("buyer", 11, 100, 0)]);
        assert!(
            settle(arena, &match_result, &quote, &base, 3)
                .unwrap_err()
                .0
                .contains("missing")
        );

        let self_taker = order("same", 3, 33, OrderSide::Buy, 100, 1, OrderTif::Gtc);
        let self_maker = order("same", 4, 33, OrderSide::Sell, 100, 1, OrderTif::Gtc);
        let self_matched = matched(arena, &self_taker, &[self_maker]);
        let (quote, base) = balances(&[("same", 33, 100, 1)]);
        assert!(
            settle(arena, &self_matched, &quote, &base, 3)
                .unwrap_err()
                .0
                .contains("same participant")
        );
    }

    #[test]
    fn cumulative_frozen_shortfall_is_rejected_by_balance_fsm() {
        let arena = &common_entity::Bump::new();
        let taker = order("buyer", 1, 11, OrderSide::Buy, 100, 2, OrderTif::Gtc);
        let makers = [
            order("seller-a", 2, 22, OrderSide::Sell, 100, 1, OrderTif::Gtc),
            order("seller-b", 3, 33, OrderSide::Sell, 100, 1, OrderTif::Gtc),
        ];
        let matched = matched(arena, &taker, &makers);
        let (quote, base) = balances(&[
            ("buyer", 11, 150, 0),
            ("seller-a", 22, 0, 1),
            ("seller-b", 33, 0, 1),
        ]);

        let failure = settle(arena, &matched, &quote, &base, 5).unwrap_err();
        assert!(failure.0.contains("frozen balance is insufficient"));
    }

    #[test]
    fn zero_seller_quote_receipt_does_not_create_a_balance_change() {
        let arena = &common_entity::Bump::new();
        let taker = order("buyer", 1, 11, OrderSide::Buy, 100, 1, OrderTif::Gtc);
        let maker = order("seller", 2, 22, OrderSide::Sell, 100, 1, OrderTif::Gtc);
        let matched = match_spot_order_from(
            arena,
            &taker,
            &[maker],
            MatchSpotOrderInput {
                lsn: MATCH_LSN,
                logical_ts: LOGICAL_TS,
                topic: 1,
                partition: 2,
                trade_id_start: 100,
                maker_fee_bps: 10_000,
                taker_fee_bps: 0,
            },
            0,
        )
        .expect("撮合应成功");
        let (quote, base) = balances(&[("buyer", 11, 100, 0), ("seller", 22, 0, 1)]);

        let changes = settle(arena, &matched, &quote, &base, 3).expect("结算应成功");

        assert_eq!(changes.updated_balances.len(), 3);
        assert!(
            changes.updated_balances.iter().all(
                |change| change.after().account_id() != 22 || change.after().frozen().is_zero()
            )
        );
    }

    #[test]
    fn rejects_one_balance_assigned_to_conflicting_roles() {
        let arena = &common_entity::Bump::new();
        let taker = order("buyer", 1, 11, OrderSide::Buy, 100, 1, OrderTif::Gtc);
        let maker = order("seller", 2, 22, OrderSide::Sell, 100, 1, OrderTif::Gtc);
        let matched = matched(arena, &taker, &[maker]);
        let shared_base = BalanceV2::new(
            PartyId::new("shared").expect("valid static party id"),
            99,
            u64::from(Coin::BTC.index()),
            0,
            1,
            1,
            1,
        );
        let base = BTreeMap::from([
            (
                PartyId::new("buyer").expect("valid static party id"),
                shared_base.clone(),
            ),
            (
                PartyId::new("seller").expect("valid static party id"),
                shared_base,
            ),
        ]);
        let (quote, _) = balances(&[("buyer", 11, 100, 0), ("seller", 22, 0, 1)]);

        let failure = settle(arena, &matched, &quote, &base, 3).unwrap_err();
        assert!(failure.0.contains("conflicting snapshot or role"));
    }
}
