use common_entity::{Entity, LogEntry, StateSinkV3, StateSourceV3};
use example_core_use_case::{
    WithdrawQuoteChanges, WithdrawQuoteCmd, WithdrawQuoteState, WithdrawQuoteUseCase,
};

use crate::shared::{InMemoryStore, WithdrawQuoteOutboundError, balance_key};

#[derive(Debug, Clone, Default)]
pub struct InMemoryWithdrawQuoteOutbound {
    store: InMemoryStore,
}

impl InMemoryWithdrawQuoteOutbound {
    pub fn from_store(store: InMemoryStore) -> Self {
        Self { store }
    }
}

impl StateSourceV3<WithdrawQuoteUseCase> for InMemoryWithdrawQuoteOutbound {
    type Error = WithdrawQuoteOutboundError;

    fn load_given_state(
        &self,
        cmd: &LogEntry<WithdrawQuoteCmd>,
    ) -> Result<WithdrawQuoteState, Self::Error> {
        let state = self.store.lock_state()?;
        let quote_balance = state
            .balances
            .get(&balance_key(cmd.party_id.as_str(), "USDT"))
            .cloned()
            .ok_or(WithdrawQuoteOutboundError::BalanceNotFound)?;

        Ok(WithdrawQuoteState { quote_balance })
    }
}

impl StateSinkV3<WithdrawQuoteUseCase> for InMemoryWithdrawQuoteOutbound {
    type Error = WithdrawQuoteOutboundError;

    fn replay(&mut self, changed: &WithdrawQuoteChanges) -> Result<(), Self::Error> {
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
