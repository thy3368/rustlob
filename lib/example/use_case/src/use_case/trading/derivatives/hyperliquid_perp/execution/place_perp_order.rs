use common_entity::{
    EntityError, EntityEventV7, LogEntry, ReplayableDomainEventV7, UpdatedEntityEvents,
};
use rust_decimal::Decimal;
use thiserror::Error;

use crate::entity::account::symbol::Symbol;
use crate::entity::common::{OrderBase, OrderTrigger, PriceType};
use crate::entity::{
    BalanceV2, BalanceV2Command, BalanceV2Error, OrderGroupRelation, OrderSide, OrderTif, PartyId,
    PerpOrderV3, PerpPositionV3, SpotOrderStatus,
};
use crate::support::transition_balance;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceHyperliquidPerpOrderExecution {
    Limit {
        price: Decimal,
        time_in_force: OrderTif,
    },
    Market {
        aggressive_price: Decimal,
    },
}

impl PlaceHyperliquidPerpOrderExecution {
    fn price(self) -> Decimal {
        match self {
            Self::Limit { price, .. } => price,
            Self::Market { aggressive_price } => aggressive_price,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceHyperliquidPerpOrderCmd {
    pub party_id: PartyId,
    pub symbol: Symbol,
    pub side: OrderSide,
    pub size: Decimal,
    pub reduce_only: bool,
    pub execution: PlaceHyperliquidPerpOrderExecution,
    pub cloid: Option<String>,
    pub liquidation_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceHyperliquidPerpOrderState {
    pub trading_enabled: bool,
    pub next_order_sequence: u64,
    pub min_order_size: Decimal,
    pub market_symbol: Symbol,
    pub margin_balance: BalanceV2,
    pub position: PerpPositionV3,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PlaceHyperliquidPerpOrderError {
    #[error(transparent)]
    InvalidCloid(#[from] common_entity::CloidError),
    #[error(transparent)]
    Replay(#[from] EntityError),
    #[error("size must be greater than zero")]
    InvalidSize,
    #[error("price must be greater than zero")]
    InvalidPrice,
    #[error("trading is disabled")]
    TradingDisabled,
    #[error("size is below market minimum")]
    SizeBelowMin,
    #[error("loaded state does not match command identity")]
    StateMismatch,
    #[error("invalid reduce-only order")]
    InvalidReduceOnly,
    #[error("flip order must be split into close and open orders")]
    FlipOrderRequiresSplit,
    #[error("insufficient margin balance")]
    InsufficientMarginBalance,
    #[error("arithmetic overflow while deriving order")]
    ArithmeticOverflow,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PlaceHyperliquidPerpOrderUseCase;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceHyperliquidPerpOrderChanges<'a> {
    pub created_order: Option<PerpOrderV3>,
    pub updated_margin_balance: Option<UpdatedEntityEvents<'a, BalanceV2>>,
    pub events: Vec<ReplayableDomainEventV7<&'a common_entity::Bump>>,
}

impl<'a> common_entity::ReplayableEntityChanged for PlaceHyperliquidPerpOrderChanges<'a> {
    fn replayable_events(&self) -> Vec<&ReplayableDomainEventV7<&common_entity::Bump>> {
        self.events.iter().collect()
    }
}

impl PlaceHyperliquidPerpOrderChanges<'_> {
    pub fn preallocated() -> Self {
        Self {
            created_order: None,
            updated_margin_balance: None,
            events: Vec::with_capacity(2),
        }
    }
}
pub(crate) fn compute_place_hyperliquid_perp_order_changes<'a>(
    arena: &'a common_entity::Bump,
    cmd: &LogEntry<PlaceHyperliquidPerpOrderCmd>,
    state: &PlaceHyperliquidPerpOrderState,
    out: &mut PlaceHyperliquidPerpOrderChanges<'a>,
) -> Result<(), PlaceHyperliquidPerpOrderError> {
    out.created_order = None;
    out.updated_margin_balance = None;
    out.events.clear();
    let intent = derive_intent(cmd.side, cmd.size, state.position.signed_size())?;
    let (execution, tif) = match cmd.execution {
        PlaceHyperliquidPerpOrderExecution::Limit { time_in_force, .. } => {
            (PriceType::Limit, time_in_force)
        }
        PlaceHyperliquidPerpOrderExecution::Market { .. } => (PriceType::Market, OrderTif::Ioc),
    };
    let created_order = PerpOrderV3 {
        comon_order: OrderBase {
            owner: cmd.party_id.clone(),
            order_id: state.next_order_sequence,
            symbol: cmd.symbol,
            side: cmd.side,
            limit_px: cmd.execution.price(),
            size: cmd.size,
            orig_size: cmd.size,
            execution,
            tif,
            trigger: OrderTrigger::None,
            trigger_px: None,
            group_relation: OrderGroupRelation::Standalone,
            is_position_tpsl: false,
            reduce_only: cmd.reduce_only,
            status: SpotOrderStatus::Pending,
            buy_quote_fee_reserve_frozen: Decimal::ZERO,
            buy_quote_fee_reserve_bps: 0,
            buy_quote_fee_reserve_paid: Decimal::ZERO,
            buy_quote_principal_frozen: Decimal::ZERO,
            buy_quote_principal_paid: Decimal::ZERO,
            buy_quote_principal_unfrozen: Decimal::ZERO,
            buy_quote_fee_reserve_unfrozen: Decimal::ZERO,
            sell_quote_fee_paid: Decimal::ZERO,
            sell_base_principal_frozen: Decimal::ZERO,
            sell_base_principal_unfrozen: Decimal::ZERO,
            cloid: cmd
                .cloid
                .as_deref()
                .map(common_entity::Cloid::parse)
                .transpose()?,
            created_at: cmd.logical_ts(),
            updated_at: cmd.logical_ts(),
            lsn: 0,
        },
        reduce_only: cmd.reduce_only,
        is_liquidation: cmd.liquidation_id.is_some(),
    };
    let updated_margin_balance = if matches!(intent, PlaceIntent::Open | PlaceIntent::Increase)
        && !cmd.reduce_only
    {
        let amount = required_margin(cmd.size, cmd.execution.price(), state.position.leverage())?;
        let before = state.margin_balance.clone();
        let (after, event) =
            transition_balance(arena, cmd, &before, BalanceV2Command::Freeze { amount })
                .map_err(map_balance_error)?;

        Some(UpdatedEntityEvents::new(after, [event]))
    } else {
        None
    };
    let events = &mut out.events;
    events.push(created_order.create_event(arena, cmd.metadata())?);
    if let Some(balance) = &updated_margin_balance {
        events.extend(balance.events().iter().cloned());
    }
    out.created_order = Some(created_order);
    out.updated_margin_balance = updated_margin_balance;
    Ok(())
}

impl common_entity::UseCaseV3Kernel for PlaceHyperliquidPerpOrderUseCase {
    type Command = PlaceHyperliquidPerpOrderCmd;
    type StateGiven = PlaceHyperliquidPerpOrderState;
    type Error = PlaceHyperliquidPerpOrderError;
    type StateChanged<'a> = PlaceHyperliquidPerpOrderChanges<'a>;

    fn check_command_unchecked(&self, cmd: &LogEntry<Self::Command>) -> Result<(), Self::Error> {
        if cmd.size <= Decimal::ZERO {
            return Err(PlaceHyperliquidPerpOrderError::InvalidSize);
        }
        if cmd.execution.price() <= Decimal::ZERO {
            return Err(PlaceHyperliquidPerpOrderError::InvalidPrice);
        }
        Ok(())
    }

    fn validate_state_given_unchecked(
        &self,
        cmd: &LogEntry<Self::Command>,
        state: &Self::StateGiven,
    ) -> Result<(), Self::Error> {
        if !state.trading_enabled && cmd.liquidation_id.is_none() {
            return Err(PlaceHyperliquidPerpOrderError::TradingDisabled);
        }
        if cmd.size < state.min_order_size {
            return Err(PlaceHyperliquidPerpOrderError::SizeBelowMin);
        }
        if state.market_symbol != cmd.symbol
            || state.position.party_id() != &cmd.party_id
            || state.position.coin() != cmd.symbol.base
            || state.margin_balance.party_id() != &cmd.party_id
            || state.margin_balance.coin_idx() != u64::from(cmd.symbol.quote.index())
        {
            return Err(PlaceHyperliquidPerpOrderError::StateMismatch);
        }
        let intent = derive_intent(cmd.side, cmd.size, state.position.signed_size())?;
        if cmd.reduce_only && !matches!(intent, PlaceIntent::Reduce | PlaceIntent::Close) {
            return Err(PlaceHyperliquidPerpOrderError::InvalidReduceOnly);
        }
        if matches!(intent, PlaceIntent::Open | PlaceIntent::Increase) && !cmd.reduce_only {
            let required =
                required_margin(cmd.size, cmd.execution.price(), state.position.leverage())?;
            if state.margin_balance.available() < required {
                return Err(PlaceHyperliquidPerpOrderError::InsufficientMarginBalance);
            }
        }
        Ok(())
    }

    fn compute_state_changed_into_unchecked<'a>(
        &self,
        arena: &'a common_entity::Bump,
        cmd: &LogEntry<Self::Command>,
        state: &Self::StateGiven,
        out: &mut Self::StateChanged<'a>,
    ) -> Result<(), Self::Error> {
        compute_place_hyperliquid_perp_order_changes(arena, cmd, state, out)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlaceIntent {
    Open,
    Increase,
    Reduce,
    Close,
}

fn derive_intent(
    side: OrderSide,
    size: Decimal,
    signed_position: Decimal,
) -> Result<PlaceIntent, PlaceHyperliquidPerpOrderError> {
    if signed_position.is_zero() {
        return Ok(PlaceIntent::Open);
    }
    let same_direction = matches!(side, OrderSide::Buy) == signed_position.is_sign_positive();
    if same_direction {
        return Ok(PlaceIntent::Increase);
    }
    match size.cmp(&signed_position.abs()) {
        std::cmp::Ordering::Less => Ok(PlaceIntent::Reduce),
        std::cmp::Ordering::Equal => Ok(PlaceIntent::Close),
        std::cmp::Ordering::Greater => Err(PlaceHyperliquidPerpOrderError::FlipOrderRequiresSplit),
    }
}

fn required_margin(
    size: Decimal,
    price: Decimal,
    leverage: Decimal,
) -> Result<Decimal, PlaceHyperliquidPerpOrderError> {
    if leverage <= Decimal::ZERO {
        return Err(PlaceHyperliquidPerpOrderError::ArithmeticOverflow);
    }
    size.checked_mul(price)
        .and_then(|value| value.checked_div(leverage))
        .ok_or(PlaceHyperliquidPerpOrderError::ArithmeticOverflow)
}

fn map_balance_error(error: BalanceV2Error) -> PlaceHyperliquidPerpOrderError {
    match error {
        BalanceV2Error::InsufficientAvailableBalance => {
            PlaceHyperliquidPerpOrderError::InsufficientMarginBalance
        }
        _ => PlaceHyperliquidPerpOrderError::ArithmeticOverflow,
    }
}
