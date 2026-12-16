use common_entity::{
    Entity, LogEntry, ReplayableDomainEvent, StateSinkV3, StateSourceV3, stable_string_entity_id,
};
use example_core_use_case::{
    BalanceV2, WithdrawQuoteChanges, WithdrawQuoteCmd, WithdrawQuoteState, WithdrawQuoteUseCase,
};
use mysql::prelude::Queryable;

use crate::shared::{
    ACCOUNT_TABLE, EVENT_TABLE, MySqlStore, StoreError, WithdrawQuoteOutboundError,
    event_string_field_mysql, event_u64_field_mysql, map_mysql_error, named_params,
    optional_string_param, optional_u64_param,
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

impl StateSourceV3<WithdrawQuoteUseCase> for MySqlWithdrawQuoteOutbound {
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
                account_id.as_str(),
                stable_string_entity_id(account_id.as_str()),
                stable_string_entity_id("USDT"),
                available_quote,
                0,
                version,
                0,
            )
            .map_err(|error| StoreError::InvalidBalance(error.to_string()))?,
        })
    }
}

impl MySqlWithdrawQuoteOutbound {
    fn persist_events(
        &self,
        events: &[ReplayableDomainEvent],
    ) -> Result<(), WithdrawQuoteOutboundError> {
        let mut conn = self.store.pool.get_conn().map_err(map_mysql_error)?;

        for event in events {
            conn.exec_drop(
                format!(
                    "INSERT INTO {EVENT_TABLE} (
                        entity_type, change_type, entity_id, previous_lsn, lsn, logical_ts,
                        order_id, account_id, symbol, qty, price, reserved_quote, available_quote, frozen_quote
                     ) VALUES (
                        :entity_type, :change_type, :entity_id, :previous_lsn, :lsn, :logical_ts,
                        :order_id, :account_id, :symbol, :qty, :price, :reserved_quote, :available_quote, :frozen_quote
                     )"
                ),
                named_params([
                    ("entity_type", mysql::Value::from(event.entity_type)),
                    ("change_type", mysql::Value::from(event.change_type)),
                    ("entity_id", mysql::Value::from(event.entity_id)),
                    ("previous_lsn", mysql::Value::from(event.previous_lsn)),
                    ("lsn", mysql::Value::from(event.lsn)),
                    ("logical_ts", mysql::Value::from(event.logical_ts)),
                    (
                        "order_id",
                        optional_string_param(event_string_field_mysql(event, "order_id")),
                    ),
                    (
                        "account_id",
                        optional_string_param(event_string_field_mysql(event, "account_id")),
                    ),
                    (
                        "symbol",
                        optional_string_param(event_string_field_mysql(event, "symbol")),
                    ),
                    ("qty", optional_u64_param(event_u64_field_mysql(event, "qty"))),
                    ("price", optional_u64_param(event_u64_field_mysql(event, "price"))),
                    (
                        "reserved_quote",
                        optional_u64_param(event_u64_field_mysql(event, "reserved_quote")),
                    ),
                    (
                        "available_quote",
                        optional_u64_param(event_u64_field_mysql(event, "available_quote")),
                    ),
                    (
                        "frozen_quote",
                        optional_u64_param(event_u64_field_mysql(event, "frozen_quote")),
                    ),
                ]),
            )
            .map_err(map_mysql_error)?;
        }

        Ok(())
    }

    fn replay_events(
        &self,
        events: &[ReplayableDomainEvent],
    ) -> Result<(), WithdrawQuoteOutboundError> {
        let mut conn = self.store.pool.get_conn().map_err(map_mysql_error)?;

        for event in events {
            if event.is_updated() {
                conn.exec_drop(
                    format!(
                        "UPDATE {ACCOUNT_TABLE}
                         SET available_quote = COALESCE(:available_quote, available_quote),
                             frozen_quote = COALESCE(:frozen_quote, frozen_quote),
                             version = :version
                         WHERE account_id = :account_id"
                    ),
                    named_params([
                        (
                            "account_id",
                            mysql::Value::from(
                                event_string_field_mysql(event, "account_id")
                                    .ok_or(WithdrawQuoteOutboundError::EventDecodeFailed)?,
                            ),
                        ),
                        (
                            "available_quote",
                            optional_u64_param(event_u64_field_mysql(event, "available")),
                        ),
                        (
                            "frozen_quote",
                            optional_u64_param(event_u64_field_mysql(event, "frozen")),
                        ),
                        ("version", mysql::Value::from(event.lsn)),
                    ]),
                )
                .map_err(map_mysql_error)?;
            }
        }

        Ok(())
    }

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

impl StateSinkV3<WithdrawQuoteUseCase> for MySqlWithdrawQuoteOutbound {
    type Error = WithdrawQuoteOutboundError;

    fn replay(&mut self, changed: &WithdrawQuoteChanges) -> Result<(), Self::Error> {
        let events = changed.updated_quote_balance.events();
        self.persist_events(events)?;
        self.replay_events(events)?;
        self.publish_events()
    }
}
