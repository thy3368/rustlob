use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

use common_entity::{
    Entity, EntityError, LogEntry, LogEntrySequencer, ReplayableDomainEventV7,
    ReplayableEntityChanged,
};
use example_core_entity::account::symbol::Symbol;
use example_core_entity::{
    BalanceV2, OrderGroupRelation, OrderSide, OrderType, PartyId, PlaceSpotOrderPipelineV2Cmd,
    SpotOrderV7,
};

use crate::pipe::freeze_spot_order::{FreezeSpotOrderPipeChanges, freeze_spot_order_from};
use crate::pipe::match_spot_order::{
    MatchSpotOrderInput, MatchSpotOrderPipeChanges, match_spot_order_from,
};
use crate::pipe::place_spot_order::{PlaceSpotOrderPipeChanges, place_spot_order};
use crate::pipe::settle_matched_spot_trades::{
    SettleMatchedSpotTradesError, SettleMatchedSpotTradesInput, SettleTradesPipeChanges,
    settle_matched_spot_trades_from,
};
use crate::pipe::unfreeze_matched_spot_orders::{
    UnfreezeMatchedSpotOrdersError, UnfreezeMatchedSpotOrdersPipeChanges,
    unfreeze_matched_spot_orders,
};

/// 独立现货下单 pipe_line 的分支化业务事实。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaceSpotOrderPipelineV2Changes<'a> {
    Empty,
    Resting {
        created_order: PlaceSpotOrderPipeChanges<'a>,
        frozen: FreezeSpotOrderPipeChanges<'a>,
    },
    Rejected {
        created_order: PlaceSpotOrderPipeChanges<'a>,
        frozen: FreezeSpotOrderPipeChanges<'a>,
        matched: MatchSpotOrderPipeChanges<'a>,
        unfrozen: UnfreezeMatchedSpotOrdersPipeChanges<'a>,
    },
    PartiallyFilled {
        created_order: PlaceSpotOrderPipeChanges<'a>,
        frozen: FreezeSpotOrderPipeChanges<'a>,
        matched: MatchSpotOrderPipeChanges<'a>,
        settled: SettleTradesPipeChanges<'a>,
        unfrozen: UnfreezeMatchedSpotOrdersPipeChanges<'a>,
    },
    Filled {
        created_order: PlaceSpotOrderPipeChanges<'a>,
        frozen: FreezeSpotOrderPipeChanges<'a>,
        matched: MatchSpotOrderPipeChanges<'a>,
        settled: SettleTradesPipeChanges<'a>,
        unfrozen: UnfreezeMatchedSpotOrdersPipeChanges<'a>,
    },
    CanceledAfterPartialFill {
        created_order: PlaceSpotOrderPipeChanges<'a>,
        frozen: FreezeSpotOrderPipeChanges<'a>,
        matched: MatchSpotOrderPipeChanges<'a>,
        settled: SettleTradesPipeChanges<'a>,
        unfrozen: UnfreezeMatchedSpotOrdersPipeChanges<'a>,
    },
}

impl<'a> ReplayableEntityChanged for PlaceSpotOrderPipelineV2Changes<'a> {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEventV7<&common_entity::Bump>> {
        let (created, frozen, matched, settled, unfrozen) = match self {
            Self::Empty => return Vec::default(),
            Self::Resting {
                created_order,
                frozen,
            } => (created_order, frozen, None, None, None),
            Self::Rejected {
                created_order,
                frozen,
                matched,
                unfrozen,
            } => (created_order, frozen, Some(matched), None, Some(unfrozen)),
            Self::PartiallyFilled {
                created_order,
                frozen,
                matched,
                settled,
                unfrozen,
            } => (
                created_order,
                frozen,
                Some(matched),
                Some(settled),
                Some(unfrozen),
            ),
            Self::Filled {
                created_order,
                frozen,
                matched,
                settled,
                unfrozen,
            }
            | Self::CanceledAfterPartialFill {
                created_order,
                frozen,
                matched,
                settled,
                unfrozen,
            } => (
                created_order,
                frozen,
                Some(matched),
                Some(settled),
                Some(unfrozen),
            ),
        };
        let mut events = Vec::new();
        events.extend(created.replayable_events());
        events.extend(frozen.replayable_events());
        if let Some(changes) = matched {
            events.extend(changes.replayable_events());
        }
        if let Some(changes) = settled {
            events.extend(changes.replayable_events());
        }
        if let Some(changes) = unfrozen {
            events.extend(changes.replayable_events());
        }
        events
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// 这样设计好象也合理
pub enum PlaceSpotOrderPipelineV2Error {
    InvalidInput(String),
    Place(EntityError),
    Freeze(EntityError),
    Match(EntityError),
    Settle(SettleMatchedSpotTradesError),
    Unfreeze(UnfreezeMatchedSpotOrdersError),
}

impl fmt::Display for PlaceSpotOrderPipelineV2Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput(message) => write!(f, "invalid pipe_line input: {message}"),
            Self::Place(error) => write!(f, "place order failed: {error}"),
            Self::Freeze(error) => write!(f, "freeze order failed: {error}"),
            Self::Match(error) => write!(f, "match order failed: {error}"),
            Self::Settle(error) => write!(f, "settle trades failed: {}", error.0),
            Self::Unfreeze(error) => write!(f, "unfreeze orders failed: {}", error.0),
        }
    }
}

impl std::error::Error for PlaceSpotOrderPipelineV2Error {}

/// 纯计算地执行创建、冻结、撮合、结算与终态解冻。
#[allow(clippy::too_many_arguments)]
pub fn place_spot_order_pipeline_v2<'a>(
    arena: &'a common_entity::Bump,
    command: LogEntry<PlaceSpotOrderPipelineV2Cmd>,
    maker_orders: &[SpotOrderV7],
    base_balances: &BTreeMap<PartyId, BalanceV2>,
    quote_balances: &BTreeMap<PartyId, BalanceV2>,
    trade_id_start: u64,
    maker_fee_bps: u64,
    taker_fee_bps: u64,
) -> Result<PlaceSpotOrderPipelineV2Changes<'a>, PlaceSpotOrderPipelineV2Error> {
    let lsn = command.lsn();
    validate_inputs(
        command.payload(),
        maker_orders,
        base_balances,
        quote_balances,
        trade_id_start,
        lsn,
    )?;
    run_validated_pipeline(
        arena,
        command,
        maker_orders,
        base_balances,
        quote_balances,
        trade_id_start,
        maker_fee_bps,
        taker_fee_bps,
    )
}
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_validated_pipeline<'a>(
    arena: &'a common_entity::Bump,
    command: LogEntry<PlaceSpotOrderPipelineV2Cmd>,
    maker_orders: &[SpotOrderV7],
    base_balances: &BTreeMap<PartyId, BalanceV2>,
    quote_balances: &BTreeMap<PartyId, BalanceV2>,
    trade_id_start: u64,
    maker_fee_bps: u64,
    taker_fee_bps: u64,
) -> Result<PlaceSpotOrderPipelineV2Changes<'a>, PlaceSpotOrderPipelineV2Error> {
    let lsn = command.lsn();
    let logical_ts = command.logical_ts();
    let topic = command.topic();
    let partition = command.partition();
    let created_order = place_spot_order(
        arena,
        LogEntrySequencer::derive_at(&command, 0, command.payload().clone()),
    )
    .map_err(PlaceSpotOrderPipelineV2Error::Place)?;
    let held = held_balance(created_order.after(), base_balances, quote_balances)?;
    let frozen = freeze_spot_order_from(
        arena,
        created_order.after(),
        held,
        lsn,
        1,
        logical_ts,
        topic,
        partition,
    )
    .map_err(PlaceSpotOrderPipelineV2Error::Freeze)?;

    let mut working_base_balances = base_balances.clone();
    let mut working_quote_balances = quote_balances.clone();
    replace_balance_snapshot(
        &mut working_base_balances,
        &mut working_quote_balances,
        frozen.balance.after(),
    )?;
    let match_start = 3;
    let matched = match_spot_order_from(
        arena,
        frozen.order.after(),
        maker_orders,
        MatchSpotOrderInput {
            lsn,
            logical_ts,
            topic,
            partition,
            trade_id_start,
            maker_fee_bps,
            taker_fee_bps,
        },
        match_start,
    )
    .map_err(PlaceSpotOrderPipelineV2Error::Match)?;
    let settle_start = next_command_index(match_start, &matched)?;
    let settled = settle_matched_spot_trades_from(
        arena,
        &matched,
        &working_quote_balances,
        &working_base_balances,
        SettleMatchedSpotTradesInput {
            lsn,
            logical_ts,
            topic,
            partition,
        },
        settle_start,
    )
    .map_err(PlaceSpotOrderPipelineV2Error::Settle)?;
    for balance in &settled.updated_balances {
        replace_balance_snapshot(
            &mut working_base_balances,
            &mut working_quote_balances,
            balance.after(),
        )?;
    }
    let unfreeze_previous = last_position(&settled)
        .or_else(|| last_position(&matched))
        .unwrap_or((lsn, settle_start.saturating_sub(1)));
    let unfrozen = unfreeze_matched_spot_orders(
        arena,
        frozen.order.after(),
        maker_orders,
        &matched,
        &working_quote_balances,
        &working_base_balances,
        unfreeze_previous.0,
        unfreeze_previous.1,
        logical_ts,
        topic,
        partition,
    )
    .map_err(PlaceSpotOrderPipelineV2Error::Unfreeze)?;

    Ok(match &matched {
        MatchSpotOrderPipeChanges::Resting => PlaceSpotOrderPipelineV2Changes::Resting {
            created_order,
            frozen,
        },
        MatchSpotOrderPipeChanges::Rejected { .. } => PlaceSpotOrderPipelineV2Changes::Rejected {
            created_order,
            frozen,
            matched,
            unfrozen,
        },
        MatchSpotOrderPipeChanges::PartiallyFilled { .. } => {
            PlaceSpotOrderPipelineV2Changes::PartiallyFilled {
                created_order,
                frozen,
                matched,
                settled,
                unfrozen,
            }
        }
        MatchSpotOrderPipeChanges::Filled { .. } => PlaceSpotOrderPipelineV2Changes::Filled {
            created_order,
            frozen,
            matched,
            settled,
            unfrozen,
        },
        MatchSpotOrderPipeChanges::CanceledAfterPartialFill { .. } => {
            PlaceSpotOrderPipelineV2Changes::CanceledAfterPartialFill {
                created_order,
                frozen,
                matched,
                settled,
                unfrozen,
            }
        }
    })
}

fn validate_inputs(
    command: &PlaceSpotOrderPipelineV2Cmd,
    makers: &[SpotOrderV7],
    base_balances: &BTreeMap<PartyId, BalanceV2>,
    quote_balances: &BTreeMap<PartyId, BalanceV2>,
    trade_id_start: u64,
    lsn: u64,
) -> Result<(), PlaceSpotOrderPipelineV2Error> {
    validate_place_spot_order_pipeline_v2_command(command)?;
    validate_place_spot_order_pipeline_v2_state(
        command,
        makers,
        base_balances,
        quote_balances,
        trade_id_start,
        lsn,
    )
}

pub(crate) fn validate_place_spot_order_pipeline_v2_command(
    command: &PlaceSpotOrderPipelineV2Cmd,
) -> Result<(), PlaceSpotOrderPipelineV2Error> {
    if !matches!(command.order_type, OrderType::Limit { .. }) {
        return Err(invalid("trigger orders are not supported"));
    }
    if command.relation != OrderGroupRelation::Standalone {
        return Err(invalid("TPSL and grouped orders are not supported"));
    }
    if command.order_id == 0 {
        return Err(invalid("order id must be greater than zero"));
    }
    if command.party_id.as_ref().is_empty() {
        return Err(invalid("party id must not be empty"));
    }
    if command.price <= rust_decimal::Decimal::ZERO {
        return Err(invalid("price must be greater than zero"));
    }
    if command.size <= rust_decimal::Decimal::ZERO {
        return Err(invalid("size must be greater than zero"));
    }
    Ok(())
}

pub(crate) fn validate_place_spot_order_pipeline_v2_state(
    command: &PlaceSpotOrderPipelineV2Cmd,
    makers: &[SpotOrderV7],
    base_balances: &BTreeMap<PartyId, BalanceV2>,
    quote_balances: &BTreeMap<PartyId, BalanceV2>,
    trade_id_start: u64,
    lsn: u64,
) -> Result<(), PlaceSpotOrderPipelineV2Error> {
    let first_position = (lsn, 0);
    let mut order_ids = HashSet::with_capacity(makers.len() + 1);
    order_ids.insert(command.order_id);
    validate_balance_binding(
        command.order_id,
        &command.party_id,
        command.symbol,
        base_balances,
        quote_balances,
    )?;
    for maker in makers {
        let id = maker.order_base().order_id;
        if !order_ids.insert(id) {
            return Err(invalid(format!("duplicate order {id}")));
        }
        if (maker.lsn(), maker.command_index()) >= first_position {
            return Err(invalid(format!("stale pipe_line position for order {id}")));
        }
        validate_balance_binding(
            id,
            &maker.order_base().owner,
            maker.order_base().symbol,
            base_balances,
            quote_balances,
        )?;
    }
    if !makers.is_empty() {
        let offset =
            u64::try_from(makers.len() - 1).map_err(|_| invalid("trade id range overflow"))?;
        trade_id_start
            .checked_add(offset)
            .ok_or_else(|| invalid("trade id range overflow"))?;
    }
    let mut snapshots = HashMap::<u64, &BalanceV2>::new();
    for balance in base_balances.values().chain(quote_balances.values()) {
        if (balance.lsn(), balance.command_index()) >= first_position {
            return Err(invalid(format!(
                "stale pipe_line position for balance {}",
                balance.entity_id()
            )));
        }
        if let Some(existing) = snapshots.insert(balance.entity_id(), balance) {
            if existing != balance {
                return Err(invalid(format!(
                    "conflicting snapshots for balance {}",
                    balance.entity_id()
                )));
            }
        }
    }
    Ok(())
}

fn validate_balance_binding(
    order_id: u64,
    party_id: &PartyId,
    symbol: Symbol,
    base_balances: &BTreeMap<PartyId, BalanceV2>,
    quote_balances: &BTreeMap<PartyId, BalanceV2>,
) -> Result<(), PlaceSpotOrderPipelineV2Error> {
    let base = base_balances
        .get(party_id)
        .ok_or_else(|| invalid(format!("missing base balance for order {order_id}")))?;
    let quote = quote_balances
        .get(party_id)
        .ok_or_else(|| invalid(format!("missing quote balance for order {order_id}")))?;
    if base.party_id() != party_id
        || quote.party_id() != party_id
        || base.coin_idx() != u64::from(symbol.base.index())
        || quote.coin_idx() != u64::from(symbol.quote.index())
        || base.entity_id() == quote.entity_id()
    {
        return Err(invalid(format!(
            "balance owner, account, or coin mismatch for order {order_id}"
        )));
    }
    Ok(())
}

fn held_balance<'a>(
    order: &SpotOrderV7,
    base_balances: &'a BTreeMap<PartyId, BalanceV2>,
    quote_balances: &'a BTreeMap<PartyId, BalanceV2>,
) -> Result<&'a BalanceV2, PlaceSpotOrderPipelineV2Error> {
    let facts = order.order_base();
    match order.order_base().side {
        OrderSide::Buy => quote_balances.get(&facts.owner),
        OrderSide::Sell => base_balances.get(&facts.owner),
    }
    .ok_or_else(|| invalid(format!("missing held balance for order {}", facts.order_id)))
}

fn replace_balance_snapshot(
    base_balances: &mut BTreeMap<PartyId, BalanceV2>,
    quote_balances: &mut BTreeMap<PartyId, BalanceV2>,
    after: &BalanceV2,
) -> Result<(), PlaceSpotOrderPipelineV2Error> {
    let target_id = after.entity_id();
    let mut replaced = false;
    for balance in base_balances
        .values_mut()
        .chain(quote_balances.values_mut())
    {
        if balance.entity_id() == target_id {
            *balance = after.clone();
            replaced = true;
        }
    }
    if !replaced {
        return Err(invalid(format!("unknown updated balance {target_id}")));
    }
    Ok(())
}

fn next_command_index(
    start: u32,
    changes: &impl ReplayableEntityChanged,
) -> Result<u32, PlaceSpotOrderPipelineV2Error> {
    let count = u32::try_from(changes.replayable_events().len())
        .map_err(|_| invalid("command index overflow"))?;
    start
        .checked_add(count)
        .ok_or_else(|| invalid("command index overflow"))
}

fn last_position(changes: &impl ReplayableEntityChanged) -> Option<(u64, u32)> {
    changes
        .replayable_events()
        .into_iter()
        .map(|event| (event.lsn, event.command_index))
        .max()
}

fn invalid(message: impl Into<String>) -> PlaceSpotOrderPipelineV2Error {
    PlaceSpotOrderPipelineV2Error::InvalidInput(message.into())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use example_core_entity::account::coin::Coin;
    use example_core_entity::entity::common::PriceType;
    use example_core_entity::entity::common::common_order::OrderBase;
    use example_core_entity::{OrderTif, SpotOrderStatus};
    use rust_decimal::Decimal;

    use super::*;

    fn symbol() -> Symbol {
        Symbol::new(1, Coin::BTC, Coin::USDT)
    }

    fn balance(owner: &str, account_id: u64, coin: Coin) -> BalanceV2 {
        BalanceV2::new(
            PartyId::new(owner).unwrap(),
            account_id,
            u64::from(coin.index()),
            1_000,
            0,
            1,
            1,
        )
    }

    fn order(owner: &str, side: OrderSide) -> SpotOrderV7 {
        SpotOrderV7::from_record(OrderBase {
            owner: PartyId::new(owner).unwrap(),
            order_id: 1,
            symbol: symbol(),
            side,
            limit_px: Decimal::from(100),
            size: Decimal::ONE,
            orig_size: Decimal::ONE,
            execution: PriceType::Limit,
            tif: OrderTif::Gtc,
            status: SpotOrderStatus::Open,
            lsn: 1,
            ..OrderBase::default()
        })
        .expect("测试订单应有效")
    }

    #[test]
    fn held_balance_is_selected_by_party_and_order_side() {
        let party = PartyId::new("alice").expect("valid static party id");
        let base = balance("alice", 10, Coin::BTC);
        let quote = balance("alice", 11, Coin::USDT);
        let base_balances = BTreeMap::from([(party.clone(), base.clone())]);
        let quote_balances = BTreeMap::from([(party, quote.clone())]);

        assert_eq!(
            held_balance(
                &order("alice", OrderSide::Buy),
                &base_balances,
                &quote_balances
            ),
            Ok(&quote)
        );
        assert_eq!(
            held_balance(
                &order("alice", OrderSide::Sell),
                &base_balances,
                &quote_balances
            ),
            Ok(&base)
        );
    }

    #[test]
    fn balance_binding_rejects_missing_party_and_invalid_snapshot_binding() {
        let party = PartyId::new("alice").expect("valid static party id");
        let valid_base = balance("alice", 10, Coin::BTC);
        let valid_quote = balance("alice", 11, Coin::USDT);

        let missing =
            validate_balance_binding(1, &party, symbol(), &BTreeMap::new(), &BTreeMap::new());
        assert!(matches!(
            missing,
            Err(PlaceSpotOrderPipelineV2Error::InvalidInput(_))
        ));

        let invalid_pairs = [
            (balance("bob", 10, Coin::BTC), valid_quote.clone()),
            (balance("alice", 10, Coin::USDT), valid_quote.clone()),
            (valid_base.clone(), balance("alice", 11, Coin::BTC)),
            (valid_base.clone(), balance("alice", 10, Coin::BTC)),
        ];
        for (base, quote) in invalid_pairs {
            let result = validate_balance_binding(
                1,
                &party,
                symbol(),
                &BTreeMap::from([(party.clone(), base)]),
                &BTreeMap::from([(party.clone(), quote)]),
            );
            assert!(matches!(
                result,
                Err(PlaceSpotOrderPipelineV2Error::InvalidInput(_))
            ));
        }
    }
}
