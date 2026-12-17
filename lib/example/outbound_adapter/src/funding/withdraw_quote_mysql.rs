use common_entity::{LogEntry, StateSinkV4, StateSourceV4, stable_string_entity_id};
use example_core_use_case::{
    BalanceV2, WithdrawQuoteChanges, WithdrawQuoteCmd, WithdrawQuoteState, WithdrawQuoteUseCase,
};
use mysql::prelude::Queryable;

use crate::shared::{
    ACCOUNT_TABLE, EVENT_TABLE, MySqlStore, StoreError, WithdrawQuoteOutboundError,
    map_mysql_error, named_params,
};

#[derive(Debug, Clone)]
pub struct MySqlWithdrawQuoteOutbound {
    store: MySqlStore,
}

impl MySqlWithdrawQuoteOutbound {
    pub fn from_store(store: MySqlStore) -> Self {
        Self { store }
    }
}

impl StateSourceV4<WithdrawQuoteUseCase> for MySqlWithdrawQuoteOutbound {
    type Error = WithdrawQuoteOutboundError;

    fn load_given_state(
        &self,
        cmd: &LogEntry<WithdrawQuoteCmd>,
    ) -> Result<WithdrawQuoteState, Self::Error> {
        let mut conn = self.store.pool.get_conn().map_err(map_mysql_error)?;

        let account_row: Option<(String, u64, u64)> = conn
            .exec_first(
                format!(
                    "SELECT account_id, available_quote, version
                     FROM {ACCOUNT_TABLE}
                     WHERE account_id = :account_id"
                ),
                named_params([("account_id", mysql::Value::from(cmd.party_id.as_str()))]),
            )
            .map_err(map_mysql_error)?;
        let (account_id, available_quote, version) =
            account_row.ok_or(WithdrawQuoteOutboundError::BalanceNotFound)?;

        Ok(WithdrawQuoteState {
            quote_balance: BalanceV2::new(
                common_entity::PartyId::new(&account_id)
                    .map_err(|error| StoreError::InvalidBalance(error.to_string()))?,
                stable_string_entity_id(account_id.as_str()),
                stable_string_entity_id("USDT"),
                available_quote,
                0,
                version,
                0,
            ),
        })
    }
}

impl MySqlWithdrawQuoteOutbound {
    fn publish_events(&self) -> Result<(), WithdrawQuoteOutboundError> {
        let mut conn = self.store.pool.get_conn().map_err(map_mysql_error)?;
        conn.query_drop(format!(
            "UPDATE {EVENT_TABLE}
             SET published_at = CURRENT_TIMESTAMP
             WHERE published_at IS NULL"
        ))
        .map_err(map_mysql_error)?;
        Ok(())
    }
}

impl StateSinkV4<WithdrawQuoteUseCase> for MySqlWithdrawQuoteOutbound {
    type Error = WithdrawQuoteOutboundError;

    fn replay(&mut self, changed: &WithdrawQuoteChanges) -> Result<(), Self::Error> {
        let events = changed.updated_quote_balance.events();
        self.store.store_quote_events(
            changed.updated_quote_balance.after().party_id().as_str(),
            events,
            Self::Error::EventDecodeFailed,
        )?;
        self.publish_events()
    }
}
