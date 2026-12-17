use std::collections::{BTreeMap, HashMap};

use common_entity::{
    Entity, EntityEventV7, LogEntrySequencer, ReplayableDomainEventV7, ReplayableEntityChanged,
    UpdatedEntityEvents,
};
use example_core_entity::{
    BalanceV2, BalanceV2Command, OrderSide, PartyId, SpotOrderStatus, SpotOrderV7,
};
use rust_decimal::Decimal;

use super::match_spot_order::MatchSpotOrderPipeChanges;

/// 撮合后释放订单冻结资金失败。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnfreezeMatchedSpotOrdersError(pub String);

/// 撮合终态订单解冻阶段产生的余额变化。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnfreezeMatchedSpotOrdersPipeChanges<'a> {
    pub updated_balances: Vec<UpdatedEntityEvents<'a, BalanceV2>>,
}

impl<'a> ReplayableEntityChanged for UnfreezeMatchedSpotOrdersPipeChanges<'a> {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEventV7<&common_entity::Bump>> {
        self.updated_balances
            .iter()
            .flat_map(ReplayableEntityChanged::replayable_events)
            .collect()
    }
}

#[derive(Debug, Clone)]
struct AggregatedRelease {
    balance: BalanceV2,
    amount: Decimal,
}

#[derive(Debug, Clone, Copy)]
struct MatchEventMetadata {
    lsn: u64,
    last_command_index: u32,
    logical_ts: u64,
    topic: u8,
    partition: u8,
}

/// 使用显式定序元数据释放终态订单仍持有的冻结资金。
pub fn unfreeze_matched_spot_orders<'a>(
    arena: &'a common_entity::Bump,
    taker_before: &SpotOrderV7,
    makers_before: &[SpotOrderV7],
    matched: &MatchSpotOrderPipeChanges,
    quote_balances: &BTreeMap<PartyId, BalanceV2>,
    base_balances: &BTreeMap<PartyId, BalanceV2>,
    previous_lsn: u64,
    previous_command_index: u32,
    logical_ts: u64,
    topic: u8,
    partition: u8,
) -> Result<UnfreezeMatchedSpotOrdersPipeChanges<'a>, UnfreezeMatchedSpotOrdersError> {
    let changes = changed_orders(matched);
    if changes.is_empty() {
        return Ok(UnfreezeMatchedSpotOrdersPipeChanges {
            updated_balances: Vec::new(),
        });
    }
    let matched_metadata = validate_match_event_metadata(&changes)?;
    if (previous_lsn, previous_command_index)
        < (matched_metadata.lsn, matched_metadata.last_command_index)
    {
        return Err(error("unfreeze position precedes matched order events"));
    }
    let metadata = MatchEventMetadata {
        lsn: previous_lsn,
        last_command_index: previous_command_index,
        logical_ts,
        topic,
        partition,
    };
    let before_by_id = index_before_orders(taker_before, makers_before)?;
    let mut releases = BTreeMap::<u64, AggregatedRelease>::new();

    for changed in changes {
        let order_id = changed.after().order_base().order_id;
        let before = before_by_id
            .get(&order_id)
            .ok_or_else(|| error(format!("missing before order {order_id}")))?;
        validate_changed_order(before, changed)?;
        let after = changed.after();
        if !matches!(
            after.status(),
            SpotOrderStatus::Filled | SpotOrderStatus::Canceled | SpotOrderStatus::Rejected
        ) {
            continue;
        }
        let amount = after
            .terminal_unfreeze_delta(before)
            .map_err(|cause| {
                error(format!(
                    "invalid terminal unfreeze for order {order_id}: {cause}"
                ))
            })?
            .amount();
        if amount < Decimal::ZERO {
            return Err(error(format!("negative unfreeze for order {order_id}")));
        }
        if amount == Decimal::ZERO {
            continue;
        }
        let balance = select_held_balance(before, quote_balances, base_balances)?;
        let balance_id = balance.entity_id();
        match releases.get_mut(&balance_id) {
            Some(release) => {
                if release.balance != *balance {
                    return Err(error(format!(
                        "conflicting snapshots for balance {balance_id}"
                    )));
                }
                release.amount = release
                    .amount
                    .checked_add(amount)
                    .ok_or_else(|| error(format!("release overflow for balance {balance_id}")))?;
            }
            None => {
                releases.insert(
                    balance_id,
                    AggregatedRelease {
                        balance: balance.clone(),
                        amount,
                    },
                );
            }
        }
    }

    for (balance_id, release) in &releases {
        if release.amount <= Decimal::ZERO || release.balance.frozen() < release.amount {
            return Err(error(format!(
                "invalid or insufficient release for balance {balance_id}"
            )));
        }
    }
    Ok(UnfreezeMatchedSpotOrdersPipeChanges {
        updated_balances: transition_balances(arena, releases, metadata)?,
    })
}

fn changed_orders<'a>(
    matched: &'a MatchSpotOrderPipeChanges<'a>,
) -> Vec<&'a UpdatedEntityEvents<'a, SpotOrderV7>> {
    match matched {
        MatchSpotOrderPipeChanges::Resting => Vec::new(),
        MatchSpotOrderPipeChanges::Rejected { taker } => vec![taker],
        MatchSpotOrderPipeChanges::PartiallyFilled { taker, makers, .. }
        | MatchSpotOrderPipeChanges::Filled { taker, makers, .. }
        | MatchSpotOrderPipeChanges::CanceledAfterPartialFill { taker, makers, .. } => {
            let mut changes = Vec::with_capacity(1 + makers.len());
            changes.push(taker);
            changes.extend(makers);
            changes
        }
    }
}

fn index_before_orders<'a>(
    taker: &'a SpotOrderV7,
    makers: &'a [SpotOrderV7],
) -> Result<HashMap<u64, &'a SpotOrderV7>, UnfreezeMatchedSpotOrdersError> {
    let mut orders = HashMap::with_capacity(1 + makers.len());
    orders.insert(taker.order_base().order_id, taker);
    for maker in makers {
        let order_id = maker.order_base().order_id;
        if orders.insert(order_id, maker).is_some() {
            return Err(error(format!("duplicate before order {order_id}")));
        }
    }
    Ok(orders)
}

fn validate_changed_order(
    before: &SpotOrderV7,
    changed: &UpdatedEntityEvents<SpotOrderV7>,
) -> Result<(), UnfreezeMatchedSpotOrdersError> {
    let after = changed.after();
    if before.order_base().order_id != after.order_base().order_id
        || before.order_base().owner != after.order_base().owner
        || before.order_base().symbol != after.order_base().symbol
        || before.order_base().side != after.order_base().side
        || changed.events().last().is_none_or(|event| {
            (event.previous_lsn, event.previous_command_index)
                != (before.lsn(), before.command_index())
        })
    {
        return Err(error(format!(
            "order identity or predecessor mismatch for order {}",
            after.order_base().order_id
        )));
    }
    Ok(())
}

fn validate_match_event_metadata(
    changes: &[&UpdatedEntityEvents<SpotOrderV7>],
) -> Result<MatchEventMetadata, UnfreezeMatchedSpotOrdersError> {
    let first = changes
        .first()
        .and_then(|change| change.events().last())
        .ok_or_else(|| error("matched order changes contain no event"))?;
    let mut metadata = MatchEventMetadata {
        lsn: first.lsn,
        last_command_index: first.command_index,
        logical_ts: first.logical_ts,
        topic: first.t,
        partition: first.p,
    };
    for event in changes.iter().filter_map(|change| change.events().last()) {
        if event.lsn != first.lsn
            || event.logical_ts != first.logical_ts
            || event.t != first.t
            || event.p != first.p
        {
            return Err(error("matched order event metadata mismatch"));
        }
        metadata.last_command_index = metadata.last_command_index.max(event.command_index);
    }
    Ok(metadata)
}

fn select_held_balance<'a>(
    order: &SpotOrderV7,
    quote_balances: &'a BTreeMap<PartyId, BalanceV2>,
    base_balances: &'a BTreeMap<PartyId, BalanceV2>,
) -> Result<&'a BalanceV2, UnfreezeMatchedSpotOrdersError> {
    let facts = order.order_base();
    let (balance, expected_coin) = match facts.side {
        OrderSide::Buy => (
            quote_balances.get(&facts.owner),
            u64::from(facts.symbol.quote.index()),
        ),
        OrderSide::Sell => (
            base_balances.get(&facts.owner),
            u64::from(facts.symbol.base.index()),
        ),
    };
    let balance = balance
        .ok_or_else(|| error(format!("missing held balance for order {}", facts.order_id)))?;
    if balance.party_id() != &facts.owner || balance.coin_idx() != expected_coin {
        return Err(error(format!(
            "held balance owner or coin mismatch for order {}",
            facts.order_id
        )));
    }
    Ok(balance)
}

fn transition_balances<'a>(
    arena: &'a common_entity::Bump,
    releases: BTreeMap<u64, AggregatedRelease>,
    metadata: MatchEventMetadata,
) -> Result<Vec<UpdatedEntityEvents<'a, BalanceV2>>, UnfreezeMatchedSpotOrdersError> {
    let mut output = Vec::with_capacity(releases.len());
    for (offset, release) in releases.into_values().enumerate() {
        let increment =
            u32::try_from(offset + 1).map_err(|_| error("balance event position overflow"))?;
        let command_index = metadata
            .last_command_index
            .checked_add(increment)
            .ok_or_else(|| error("balance event position overflow"))?;
        let command = LogEntrySequencer::from_metadata_with_topic_at(
            metadata.topic,
            metadata.partition,
            metadata.lsn,
            command_index,
            metadata.logical_ts,
            0,
            *release.balance.party_id(),
            BalanceV2Command::UnfreezeAndPay {
                unfreeze_amount: release.amount,
                payment_amount: Decimal::ZERO,
            },
        );
        let mut after = release.balance.clone();
        let mut event = common_entity::ReplayableDomainEventV7::slot(arena, BalanceV2::FIELD_COUNT);
        crate::support::transition_fsm_with_event(
            &release.balance,
            command,
            &mut after,
            &mut event,
        )
        .map_err(|cause| error(format!("balance transition failed: {cause}")))?;
        output.push(UpdatedEntityEvents::new(after, [event]));
    }
    Ok(output)
}

fn error(message: impl Into<String>) -> UnfreezeMatchedSpotOrdersError {
    UnfreezeMatchedSpotOrdersError(message.into())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use common_entity::{
        Entity, EntityEventV7, LogEntrySequencer, ReplayableEntityChanged, UpdatedEntityEvents,
    };
    use example_core_entity::account::coin::Coin;
    use example_core_entity::account::symbol::Symbol;
    use example_core_entity::entity::common::PriceType;
    use example_core_entity::entity::common::common_order::OrderBase;
    use example_core_entity::{
        BalanceV2, BalanceV2Command, OrderSide, OrderTif, PartyId, SpotOrderStatus, SpotOrderV7,
    };
    use rust_decimal::Decimal;

    use super::{
        AggregatedRelease, MatchEventMetadata, UnfreezeMatchedSpotOrdersPipeChanges,
        select_held_balance, transition_balances,
    };

    fn symbol() -> Symbol {
        Symbol::new(1, Coin::BTC, Coin::USDT)
    }

    fn order(owner: &str, order_id: u64, side: OrderSide) -> SpotOrderV7 {
        SpotOrderV7::from_record(OrderBase {
            owner: PartyId::new(owner).unwrap(),
            order_id,
            symbol: symbol(),
            side,
            limit_px: Decimal::from(100),
            size: Decimal::ONE,
            orig_size: Decimal::ONE,
            execution: PriceType::Limit,
            tif: OrderTif::Gtc,
            status: SpotOrderStatus::Open,
            buy_quote_principal_frozen: if side == OrderSide::Buy {
                Decimal::from(100)
            } else {
                Decimal::ZERO
            },
            sell_base_principal_frozen: if side == OrderSide::Sell {
                Decimal::ONE
            } else {
                Decimal::ZERO
            },
            lsn: 1,
            ..OrderBase::default()
        })
        .expect("测试订单应有效")
    }

    fn balance(owner: &str, account_id: u64, coin: Coin, frozen: i64) -> BalanceV2 {
        BalanceV2::new(
            PartyId::new(owner).unwrap(),
            account_id,
            u64::from(coin.index()),
            0,
            frozen,
            1,
            1,
        )
    }

    fn updated_balance<'a>(
        arena: &'a common_entity::Bump,
        party_id: u64,
        coin_idx: u64,
        command_index: u32,
    ) -> UpdatedEntityEvents<'a, BalanceV2> {
        let before = BalanceV2::new(party_id.into(), party_id, coin_idx, 10, 2, 1, 1);
        let command = LogEntrySequencer::from_metadata_with_topic_at(
            4,
            5,
            2,
            command_index,
            3,
            0,
            party_id.into(),
            BalanceV2Command::UnfreezeAndPay {
                unfreeze_amount: Decimal::ONE,
                payment_amount: Decimal::ZERO,
            },
        );
        let mut after = before.clone();
        let mut event = common_entity::ReplayableDomainEventV7::slot(arena, BalanceV2::FIELD_COUNT);
        crate::support::transition_fsm_with_event(&before, command, &mut after, &mut event)
            .expect("余额解冻应成功");
        UpdatedEntityEvents::new(after, [event])
    }

    #[test]
    fn no_unfreeze_changes_project_no_events() {
        // Rule: 无需释放冻结资金时，阶段结果和事件投影都必须为空。
        // Given: 解冻阶段没有产生余额变化。
        let changes = UnfreezeMatchedSpotOrdersPipeChanges {
            updated_balances: Vec::new(),
        };

        // When: 投影阶段事件。
        let events = changes.replayable_events();

        // Then: 业务变化和投影事件均为空。
        assert!(changes.updated_balances.is_empty());
        assert!(events.is_empty());
    }

    #[test]
    fn multiple_unfreeze_changes_preserve_balance_and_event_order() {
        let arena = &common_entity::Bump::new();
        // Rule: 解冻事件必须按 updated_balances 的业务顺序稳定投影。
        // Given: 两个余额依次完成解冻。
        let first = updated_balance(arena, 10, 1, 7);
        let second = updated_balance(arena, 20, 2, 8);
        let expected_entity_ids = [first.after().entity_id(), second.after().entity_id()];
        let changes = UnfreezeMatchedSpotOrdersPipeChanges {
            updated_balances: vec![first, second],
        };

        // When: 投影阶段事件。
        let events = changes.replayable_events();

        // Then: 先保留完整余额变化，再以相同顺序展平底层事件。
        assert_eq!(changes.updated_balances.len(), 2);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].entity_id, expected_entity_ids[0]);
        assert_eq!(events[0].command_index, 7);
        assert_eq!(events[1].entity_id, expected_entity_ids[1]);
        assert_eq!(events[1].command_index, 8);
    }

    #[test]
    fn held_balance_is_selected_by_order_side_and_owner() {
        let owner = PartyId::new("party-1").expect("valid static party id");
        let quote = balance("party-1", 10, Coin::USDT, 100);
        let base = balance("party-1", 10, Coin::BTC, 1);
        let quote_id = quote.entity_id();
        let base_id = base.entity_id();
        let quote_balances = BTreeMap::from([(owner.clone(), quote)]);
        let base_balances = BTreeMap::from([(owner, base)]);

        assert_eq!(
            select_held_balance(
                &order("party-1", 1, OrderSide::Buy),
                &quote_balances,
                &base_balances,
            )
            .expect("买单应选择 quote balance")
            .entity_id(),
            quote_id
        );
        assert_eq!(
            select_held_balance(
                &order("party-1", 2, OrderSide::Sell),
                &quote_balances,
                &base_balances,
            )
            .expect("卖单应选择 base balance")
            .entity_id(),
            base_id
        );
    }

    #[test]
    fn held_balance_rejects_missing_owner_or_wrong_binding() {
        let buy = order("party-1", 7, OrderSide::Buy);
        let missing = select_held_balance(&buy, &BTreeMap::new(), &BTreeMap::new())
            .expect_err("缺少 party balance 必须失败");
        assert!(missing.0.contains("order 7"));

        let owner = PartyId::new("party-1").expect("valid static party id");
        let wrong_owner =
            BTreeMap::from([(owner.clone(), balance("party-2", 10, Coin::USDT, 100))]);
        let wrong_coin = BTreeMap::from([(owner, balance("party-1", 10, Coin::BTC, 100))]);
        for quote_balances in [&wrong_owner, &wrong_coin] {
            let error = select_held_balance(&buy, quote_balances, &BTreeMap::new())
                .expect_err("owner 或 coin 不匹配必须失败");
            assert!(error.0.contains("owner or coin mismatch for order 7"));
        }
    }

    #[test]
    fn aggregated_releases_transition_once_in_balance_id_order() {
        let arena = &common_entity::Bump::new();
        let first = balance("party-2", 20, Coin::BTC, 5);
        let second = balance("party-1", 10, Coin::BTC, 5);
        let expected_ids = {
            let mut ids = [first.entity_id(), second.entity_id()];
            ids.sort_unstable();
            ids
        };
        let releases = BTreeMap::from([
            (
                first.entity_id(),
                AggregatedRelease {
                    balance: first,
                    amount: Decimal::from(3),
                },
            ),
            (
                second.entity_id(),
                AggregatedRelease {
                    balance: second,
                    amount: Decimal::from(2),
                },
            ),
        ]);

        let changes = transition_balances(
            arena,
            releases,
            MatchEventMetadata {
                lsn: 9,
                last_command_index: 4,
                logical_ts: 10,
                topic: 1,
                partition: 2,
            },
        )
        .expect("聚合释放应成功");

        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0].after().entity_id(), expected_ids[0]);
        assert_eq!(changes[1].after().entity_id(), expected_ids[1]);
        assert_eq!(changes[0].after().command_index(), 5);
        assert_eq!(changes[1].after().command_index(), 6);
    }
}
