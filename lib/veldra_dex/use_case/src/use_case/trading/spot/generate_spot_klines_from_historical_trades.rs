use common_entity::{EntityEventV7, LogEntry, ReplayableDomainEventV7};
use example_core_entity::TradeBase;
use example_core_entity::account::symbol::Symbol;
use example_core_entity::spot::SpotTradeV3;
use rust_decimal::Decimal;
use thiserror::Error;

use crate::entity::SpotKline;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenerateSpotKlinesFromHistoricalTradesCmd {
    pub party_id: String,
    pub symbol: Symbol,
    pub interval_ns: u64,
    pub range_start_ns: u64,
    pub range_end_ns: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenerateSpotKlinesFromHistoricalTradesState {
    pub trades: Vec<SpotTradeV3>,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum GenerateSpotKlinesFromHistoricalTradesError {
    #[error("party_id must not be empty")]
    InvalidPartyId,
    #[error("interval_ns must be greater than zero")]
    InvalidIntervalNs,
    #[error("range_start_ns must be less than range_end_ns")]
    InvalidRange,
    #[error("trade {trade_id} symbol does not match command")]
    TradeSymbolMismatch { trade_id: u64 },
    #[error("trade {trade_id} created_at is outside the requested range")]
    TradeOutsideRange { trade_id: u64, created_at_ns: u64 },
    #[error("trade {trade_id} price must be greater than zero")]
    InvalidTradePrice { trade_id: u64 },
    #[error("trade {trade_id} amount must be greater than zero")]
    InvalidTradeAmount { trade_id: u64 },
    #[error("arithmetic overflow while generating spot klines")]
    ArithmeticOverflow,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenerateSpotKlinesFromHistoricalTradesChanges<'a> {
    pub created_klines: bumpalo::collections::Vec<'a, SpotKline>,
    pub events: bumpalo::collections::Vec<'a, ReplayableDomainEventV7<&'a common_entity::Bump>>,
}

impl<'a> common_entity::ReplayableEntityChanged
    for GenerateSpotKlinesFromHistoricalTradesChanges<'a>
{
    fn replayable_events(&self) -> Vec<&ReplayableDomainEventV7<&common_entity::Bump>> {
        self.events.iter().collect()
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct GenerateSpotKlinesFromHistoricalTradesUseCase;

impl common_entity::UseCaseV4Kernel for GenerateSpotKlinesFromHistoricalTradesUseCase {
    type Command = GenerateSpotKlinesFromHistoricalTradesCmd;
    type StateGiven = GenerateSpotKlinesFromHistoricalTradesState;
    type Error = GenerateSpotKlinesFromHistoricalTradesError;
    type StateChanged<'a> = GenerateSpotKlinesFromHistoricalTradesChanges<'a>;

    fn check_command_unchecked(&self, cmd: &LogEntry<Self::Command>) -> Result<(), Self::Error> {
        if cmd.party_id.is_empty() {
            return Err(Self::Error::InvalidPartyId);
        }
        if cmd.interval_ns == 0 {
            return Err(Self::Error::InvalidIntervalNs);
        }
        if cmd.range_start_ns >= cmd.range_end_ns {
            return Err(Self::Error::InvalidRange);
        }
        Ok(())
    }

    fn validate_state_given_unchecked(
        &self,
        cmd: &LogEntry<Self::Command>,
        state: &Self::StateGiven,
    ) -> Result<(), Self::Error> {
        for trade in &state.trades {
            let fact = &trade.comon_trade;
            if fact.symbol != cmd.symbol {
                return Err(Self::Error::TradeSymbolMismatch {
                    trade_id: fact.trade_id,
                });
            }
            if !(cmd.range_start_ns..cmd.range_end_ns).contains(&fact.created_at) {
                return Err(Self::Error::TradeOutsideRange {
                    trade_id: fact.trade_id,
                    created_at_ns: fact.created_at,
                });
            }
            if fact.price <= Decimal::ZERO {
                return Err(Self::Error::InvalidTradePrice {
                    trade_id: fact.trade_id,
                });
            }
            if fact.size <= Decimal::ZERO {
                return Err(Self::Error::InvalidTradeAmount {
                    trade_id: fact.trade_id,
                });
            }
        }
        Ok(())
    }

    fn compute_state_changed_unchecked<'a>(
        &self,
        arena: &'a common_entity::Bump,
        cmd: &LogEntry<Self::Command>,
        state: &Self::StateGiven,
    ) -> Result<Self::StateChanged<'a>, Self::Error> {
        let mut created_klines =
            bumpalo::collections::Vec::with_capacity_in(state.trades.len(), arena);

        // 排序后同一时间桶连续，只需保留当前累加器。
        let trades = arena.alloc_slice_fill_iter(state.trades.iter().map(|t| &t.comon_trade));
        trades.sort_unstable_by_key(|trade| (trade.created_at, trade.trade_id));
        for group in
            trades.chunk_by(|a, b| a.created_at / cmd.interval_ns == b.created_at / cmd.interval_ns)
        {
            let Some((&first, rest)) = group.split_first() else {
                continue;
            };
            let open_time_ns = first.created_at - first.created_at % cmd.interval_ns;
            let notional = |trade: &TradeBase| {
                trade
                    .price
                    .checked_mul(trade.size)
                    .ok_or(Self::Error::ArithmeticOverflow)
            };
            let mut bucket = KlineAccumulator::first(first, notional(first)?);
            for trade in rest {
                bucket.add(trade, notional(trade)?)?;
            }
            let close_time_ns = open_time_ns
                .checked_add(cmd.interval_ns - 1)
                .ok_or(Self::Error::ArithmeticOverflow)?;
            created_klines.push(SpotKline::new(
                cmd.symbol,
                cmd.interval_ns,
                open_time_ns,
                close_time_ns,
                bucket.open_price,
                bucket.high_price,
                bucket.low_price,
                bucket.close_price,
                bucket.volume_base,
                bucket.volume_quote,
                bucket.trade_count,
                bucket.first_trade_id,
                bucket.last_trade_id,
            ));
        }
        let mut events = bumpalo::collections::Vec::with_capacity_in(created_klines.len(), arena);
        for kline in created_klines.iter() {
            events.push(
                kline
                    .create_event(arena, cmd.metadata())
                    .map_err(|_| GenerateSpotKlinesFromHistoricalTradesError::ArithmeticOverflow)?,
            );
        }
        for (index, event) in events.iter_mut().enumerate() {
            event.command_index = u32::try_from(index)
                .map_err(|_| GenerateSpotKlinesFromHistoricalTradesError::ArithmeticOverflow)?;
        }
        Ok(GenerateSpotKlinesFromHistoricalTradesChanges {
            created_klines,
            events,
        })
    }
}

struct KlineAccumulator {
    open_price: Decimal,
    high_price: Decimal,
    low_price: Decimal,
    close_price: Decimal,
    volume_base: Decimal,
    volume_quote: Decimal,
    trade_count: u64,
    first_trade_id: u64,
    last_trade_id: u64,
}

impl KlineAccumulator {
    fn first(trade: &TradeBase, notional: Decimal) -> Self {
        Self {
            open_price: trade.price,
            high_price: trade.price,
            low_price: trade.price,
            close_price: trade.price,
            volume_base: trade.size,
            volume_quote: notional,
            trade_count: 1,
            first_trade_id: trade.trade_id,
            last_trade_id: trade.trade_id,
        }
    }
    fn add(
        &mut self,
        trade: &TradeBase,
        notional: Decimal,
    ) -> Result<(), GenerateSpotKlinesFromHistoricalTradesError> {
        self.high_price = self.high_price.max(trade.price);
        self.low_price = self.low_price.min(trade.price);
        self.close_price = trade.price;
        self.volume_base = self
            .volume_base
            .checked_add(trade.size)
            .ok_or(GenerateSpotKlinesFromHistoricalTradesError::ArithmeticOverflow)?;
        self.volume_quote = self
            .volume_quote
            .checked_add(notional)
            .ok_or(GenerateSpotKlinesFromHistoricalTradesError::ArithmeticOverflow)?;
        self.trade_count = self
            .trade_count
            .checked_add(1)
            .ok_or(GenerateSpotKlinesFromHistoricalTradesError::ArithmeticOverflow)?;
        self.last_trade_id = trade.trade_id;
        Ok(())
    }
}
