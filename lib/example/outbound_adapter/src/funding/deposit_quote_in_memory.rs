use common_entity::{Entity, LogEntry, StateSinkV4, StateSourceV4};
use example_core_use_case::{
    DepositQuoteChanges, DepositQuoteCmd, DepositQuoteState, DepositQuoteUseCase,
};

use crate::shared::{DepositQuoteOutboundError, InMemoryStore, balance_key};

#[derive(Debug, Clone, Default)]
pub struct InMemoryDepositQuoteOutbound {
    store: InMemoryStore,
}

impl InMemoryDepositQuoteOutbound {
    pub fn from_store(store: InMemoryStore) -> Self {
        Self { store }
    }
}

impl StateSourceV4<DepositQuoteUseCase> for InMemoryDepositQuoteOutbound {
    type Error = DepositQuoteOutboundError;

    fn load_given_state(
        &self,
        cmd: &LogEntry<DepositQuoteCmd>,
    ) -> Result<DepositQuoteState, Self::Error> {
        let state = self.store.lock_state()?;
        let quote_balance = state
            .balances
            .get(&balance_key(cmd.party_id.as_str(), "USDT"))
            .cloned()
            .ok_or(DepositQuoteOutboundError::BalanceNotFound)?;

        Ok(DepositQuoteState { quote_balance })
    }
}

impl StateSinkV4<DepositQuoteUseCase> for InMemoryDepositQuoteOutbound {
    type Error = DepositQuoteOutboundError;

    fn replay(&mut self, changed: &DepositQuoteChanges) -> Result<(), Self::Error> {
        let mut state = self.store.lock_state()?;
        let balance = changed.updated_quote_balance.after();
        let events = changed.updated_quote_balance.events();
        let encoded = events
            .iter()
            .map(|e| e.encode())
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| Self::Error::EventDecodeFailed)?;
        state.persisted_events.extend(encoded.iter().cloned());
        state.balances.insert(
            balance_key(balance.account_id(), balance.coin_idx()),
            balance.clone(),
        );
        state.published_events.extend(encoded);
        Ok(())
    }
}
