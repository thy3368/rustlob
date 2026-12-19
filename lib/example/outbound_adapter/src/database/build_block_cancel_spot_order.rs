use base_types_v2::Symbol;
use common_entity::{Entity, EntityVersion, LogEntry, StateSinkV4, StateSourceV4};
use example_core_entity::common::identifiers::OrderId;
use example_core_entity::{OrderSide, SpotOrderV7};
use example_core_use_case::CancelSpotOrderFsmV3Changes;
use example_core_use_case::pipe_line::cancel_spot_order::{
    CancelSpotOrderFsmV3Cmd, CancelSpotOrderFsmV3State, CancelSpotOrderFsmV3UseCase,
};
use thiserror::Error;

use super::State4BuildBlock;

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq, Error)]
pub enum CancelSpotOrderBuildBlockSourceError {
    #[error("cancel target order was not found")]
    OrderNotFound,
    #[error("cancel target matches more than one order")]
    AmbiguousOrder,
    #[error("balance for the asset held by the order was not found")]
    BalanceNotFound,
    #[error("order book for the order symbol was not found")]
    LobNotFound,
}

impl StateSourceV4<CancelSpotOrderFsmV3UseCase> for State4BuildBlock {
    type Error = CancelSpotOrderBuildBlockSourceError;

    fn load_given_state(
        &self,
        command: &LogEntry<CancelSpotOrderFsmV3Cmd>,
    ) -> Result<CancelSpotOrderFsmV3State, Self::Error> {
        let mut matches = self
            .user_symbol_orders
            .iter()
            .filter(|((party_id, _), _)| party_id.as_ref() == command.party_id())
            .flat_map(|(_, orders)| orders)
            .filter(|order| matches_order(order, &command.payload().order_id));
        let order = matches
            .next()
            .ok_or(CancelSpotOrderBuildBlockSourceError::OrderNotFound)?;
        if matches.next().is_some() {
            return Err(CancelSpotOrderBuildBlockSourceError::AmbiguousOrder);
        }
        let symbol = order.order_base().symbol;
        if !self.spot_symbol_lob.contains_key(&symbol) {
            return Err(CancelSpotOrderBuildBlockSourceError::LobNotFound);
        }
        let key = (
            example_core_entity::PartyId::new(command.party_id())
                .map_err(|_| CancelSpotOrderBuildBlockSourceError::BalanceNotFound)?,
            symbol,
        );
        let balances = match order.order_base().side {
            OrderSide::Buy => &self.user_symbol_quote_balance,
            OrderSide::Sell => &self.user_symbol_base_balance,
        };
        let balance = balances
            .get(&key)
            .ok_or(CancelSpotOrderBuildBlockSourceError::BalanceNotFound)?;
        Ok(CancelSpotOrderFsmV3State {
            order: order.clone(),
            balance: balance.clone(),
        })
    }
}

fn matches_order(order: &SpotOrderV7, order_id: &OrderId) -> bool {
    match order_id {
        OrderId::Oid(oid) => order.order_base().order_id == *oid,
        OrderId::Cloid(cloid) => order.order_base().cloid == Some(*cloid),
    }
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq, Error)]
pub enum CancelSpotOrderBuildBlockSinkError {
    #[error("cancel target order was not found while replaying changes")]
    OrderNotFound,
    #[error("cancel target matches more than one order while replaying changes")]
    AmbiguousOrder,
    #[error("loaded order position is stale")]
    StaleOrderProjection,
    #[error("order book is missing the loaded order or contains a stale projection")]
    StaleLobProjection,
    #[error("order book for the changed order was not found")]
    LobNotFound,
    #[error("balance required by changes was not found")]
    BalanceNotFound,
    #[error("loaded balance position is stale")]
    StaleBalanceProjection,
    #[error("cancel changes expect one order event and at most one balance event")]
    UnexpectedChangeShape,
    #[error("failed to update the order book: {0}")]
    Lob(String),
}

fn previous_order_version(
    event: &common_entity::ReplayableDomainEventV7<&common_entity::Bump>,
) -> EntityVersion {
    EntityVersion {
        lsn: event.previous_lsn,
        command_index: event.previous_command_index,
    }
}

impl StateSinkV4<CancelSpotOrderFsmV3UseCase> for State4BuildBlock {
    type Error = CancelSpotOrderBuildBlockSinkError;

    fn replay(&mut self, changes: &CancelSpotOrderFsmV3Changes) -> Result<(), Self::Error> {
        let order_event = changes
            .order
            .events()
            .last()
            .ok_or(CancelSpotOrderBuildBlockSinkError::UnexpectedChangeShape)?;
        let balance_event = changes
            .balance
            .as_ref()
            .and_then(|change| change.events().last());
        if changes.balance.is_some() && balance_event.is_none() {
            return Err(CancelSpotOrderBuildBlockSinkError::UnexpectedChangeShape);
        }
        if order_event.entity_type != <SpotOrderV7 as Entity>::entity_type()
            || order_event.domain_event_type != 7
            || order_event.command_index != 0
            || balance_event.is_some_and(|event| event.command_index != 1)
        {
            return Err(CancelSpotOrderBuildBlockSinkError::UnexpectedChangeShape);
        }

        let mut found = self
            .user_symbol_orders
            .iter()
            .flat_map(|(key, orders)| {
                orders
                    .iter()
                    .enumerate()
                    .map(move |(index, order)| (key.clone(), index, order))
            })
            .filter(|(_, _, order)| Entity::entity_id(*order) == order_event.entity_id);
        let (key, index, order) = found
            .next()
            .ok_or(CancelSpotOrderBuildBlockSinkError::OrderNotFound)?;
        if found.next().is_some() {
            return Err(CancelSpotOrderBuildBlockSinkError::AmbiguousOrder);
        }
        if order.version() != previous_order_version(order_event) {
            return Err(CancelSpotOrderBuildBlockSinkError::StaleOrderProjection);
        }

        self.apply_changes(key, index, changes)
    }
}

impl State4BuildBlock {
    fn apply_changes(
        &mut self,
        key: (example_core_entity::PartyId, Symbol),
        index: usize,
        changes: &CancelSpotOrderFsmV3Changes,
    ) -> Result<(), CancelSpotOrderBuildBlockSinkError> {
        let orders = self
            .user_symbol_orders
            .get(&key)
            .ok_or(CancelSpotOrderBuildBlockSinkError::OrderNotFound)?;
        let current = orders
            .get(index)
            .ok_or(CancelSpotOrderBuildBlockSinkError::OrderNotFound)?;
        let order_event = changes
            .order
            .events()
            .last()
            .ok_or(CancelSpotOrderBuildBlockSinkError::UnexpectedChangeShape)?;
        if current.version() != previous_order_version(order_event) {
            return Err(CancelSpotOrderBuildBlockSinkError::StaleOrderProjection);
        }

        let after = changes.order.after();
        let symbol = after.order_base().symbol;
        let mut next_orders = orders.clone();
        next_orders[index] = after.clone();
        let mut next_lob = self
            .spot_symbol_lob
            .get(&symbol)
            .cloned()
            .ok_or(CancelSpotOrderBuildBlockSinkError::LobNotFound)?;
        if next_lob.order(current.order_base().order_id) != Some(current) {
            return Err(CancelSpotOrderBuildBlockSinkError::StaleLobProjection);
        }
        next_lob
            .insert_order(after.clone())
            .map_err(|error| CancelSpotOrderBuildBlockSinkError::Lob(error.to_string()))?;

        let next_balance = if let Some(balance_changes) = &changes.balance {
            let balances = match after.order_base().side {
                OrderSide::Buy => &self.user_symbol_quote_balance,
                OrderSide::Sell => &self.user_symbol_base_balance,
            };
            let current_balance = balances
                .get(&key)
                .ok_or(CancelSpotOrderBuildBlockSinkError::BalanceNotFound)?;
            let event = balance_changes
                .events()
                .last()
                .ok_or(CancelSpotOrderBuildBlockSinkError::UnexpectedChangeShape)?;
            if current_balance.position() != (event.previous_lsn, event.previous_command_index) {
                return Err(CancelSpotOrderBuildBlockSinkError::StaleBalanceProjection);
            }
            Some(balance_changes.after().clone())
        } else {
            None
        };

        self.user_symbol_orders.insert(key.clone(), next_orders);
        self.spot_symbol_lob.insert(symbol, next_lob);
        if let Some(balance) = next_balance {
            match after.order_base().side {
                OrderSide::Buy => self.user_symbol_quote_balance.insert(key, balance),
                OrderSide::Sell => self.user_symbol_base_balance.insert(key, balance),
            };
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use common_entity::{EntityEventV7, LogEntryMetadata, UpdatedEntityEvents};
    use example_core_entity::account::coin::Coin;
    use example_core_entity::entity::common::common_order::OrderBase;
    use example_core_entity::{PartyId, SpotOrderStatus};
    use lob_repo_v2::imp::lob_btree::LocalLobBtree;
    use rust_decimal::Decimal;

    use super::*;

    #[test]
    fn cancel_replay_requires_exact_previous_command() {
        let owner = PartyId::new("alice").unwrap();
        let symbol = Symbol::new(1, Coin::BTC, Coin::USDT);
        let key = (owner, symbol);
        let record = OrderBase {
            owner,
            symbol,
            order_id: 42,
            lsn: 10,
            limit_px: Decimal::from(100),
            size: Decimal::ONE,
            orig_size: Decimal::ONE,
            status: SpotOrderStatus::Pending,
            ..OrderBase::default()
        };
        let before = SpotOrderV7::from_record_at(record, 2).unwrap();
        let after = SpotOrderV7::from_record(OrderBase {
            status: SpotOrderStatus::Canceled,
            lsn: 11,
            ..record
        })
        .unwrap();
        let mut lob = LocalLobBtree::new(symbol);
        lob.insert_order(before).unwrap();
        let mut state = State4BuildBlock {
            next_trade_id: 1,
            maker_fee_bps: 0,
            taker_fee_bps: 0,
            spot_symbol_lob: [(symbol, lob)].into(),
            user_symbol_orders: [(key, vec![before])].into(),
            user_symbol_quote_balance: Default::default(),
            user_symbol_base_balance: Default::default(),
            user_symbol_trades: Default::default(),
        };
        let metadata = LogEntryMetadata::new_at(0, 0, 11, 0, 30, 1, owner);
        let arena = common_entity::Bump::new();
        let mut event = after.update_event(&arena, &before, &metadata).unwrap();
        event.domain_event_type = 7;
        let changes = |event| {
            CancelSpotOrderFsmV3Changes::order_only(UpdatedEntityEvents::new(after, [event]))
        };
        let mut stale = event.clone();
        stale.previous_command_index = 1;
        let original = state.clone();
        assert_eq!(
            StateSinkV4::<CancelSpotOrderFsmV3UseCase>::replay(&mut state, &changes(stale)),
            Err(CancelSpotOrderBuildBlockSinkError::StaleOrderProjection)
        );
        assert_eq!(state, original);
        StateSinkV4::<CancelSpotOrderFsmV3UseCase>::replay(&mut state, &changes(event)).unwrap();
        assert_eq!(state.user_symbol_orders[&key], [after]);
        assert_eq!(state.spot_symbol_lob[&symbol].order(42), Some(&after));
    }
}
