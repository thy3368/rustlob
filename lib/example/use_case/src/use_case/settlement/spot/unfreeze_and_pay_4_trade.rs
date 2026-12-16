use common_entity::{
    LogEntry, LogEntrySequencer, ReplayableDomainEvent, TrackDiff, UpdatedEntityEvents, UseCaseV3,
};
use example_core_entity::entity::common::order_primitives::OrderSide;
use example_core_entity::spot::spot_trade_v3::{
    SpotTradeSettlementError, SpotTradeSettlementStatus, SpotTradeV3, SpotTradeV3Command,
};
use example_core_entity::{BalanceV2, BalanceV2Command, BalanceV2Error};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// 现货成交结算在本次 use case 投影中的状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpotSettlementState {
    Unsettled,
    Settled,
}

/// 结算状态机支持的命令。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpotSettlementCommand {
    Settle,
    Inspect,
}

/// 四个余额变更 effect。金额由 `SpotTradeV3` 派生，中心只负责编排。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpotSettlementEffect {
    DebitBuyerQuoteFrozen,
    CreditBuyerBaseAvailable,
    DebitSellerBaseFrozen,
    CreditSellerQuoteAvailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum SpotSettlementCenterError {
    #[error("spot trade settlement was already completed")]
    DuplicateSettlement,
}

/// 现货成交结算的 tabular-center 投影。
///
/// 表格只决定状态转移和 effect 顺序，不计算金额，也不持有余额。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpotSettlementCenter {
    state: SpotSettlementState,
}

impl Default for SpotSettlementCenter {
    fn default() -> Self {
        Self::new()
    }
}

impl SpotSettlementCenter {
    pub const fn new() -> Self {
        Self {
            state: SpotSettlementState::Unsettled,
        }
    }

    pub const fn state(self) -> SpotSettlementState {
        self.state
    }

    pub fn dispatch(
        &mut self,
        command: SpotSettlementCommand,
    ) -> Result<&'static [SpotSettlementEffect], SpotSettlementCenterError> {
        const EFFECTS: [SpotSettlementEffect; 4] = [
            SpotSettlementEffect::DebitBuyerQuoteFrozen,
            SpotSettlementEffect::CreditBuyerBaseAvailable,
            SpotSettlementEffect::DebitSellerBaseFrozen,
            SpotSettlementEffect::CreditSellerQuoteAvailable,
        ];
        match (self.state, command) {
            (SpotSettlementState::Unsettled, SpotSettlementCommand::Settle) => {
                self.state = SpotSettlementState::Settled;
                Ok(&EFFECTS)
            }
            (SpotSettlementState::Unsettled, SpotSettlementCommand::Inspect)
            | (SpotSettlementState::Settled, SpotSettlementCommand::Inspect) => Ok(&[]),
            (SpotSettlementState::Settled, SpotSettlementCommand::Settle) => {
                Err(SpotSettlementCenterError::DuplicateSettlement)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct UnFreezeSpotOrderV2Cmd {
    pub trade_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnFreezeSpotOrderV2State {
    pub trade: SpotTradeV3,
    pub buyer_base_balance: BalanceV2,
    pub buyer_quote_balance: BalanceV2,
    pub seller_base_balance: BalanceV2,
    pub seller_quote_balance: BalanceV2,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnFreezeSpotOrderV2AfterChanges {
    pub trade: UpdatedEntityEvents<SpotTradeV3>,
    pub buyer_base_balance: UpdatedEntityEvents<BalanceV2>,
    pub buyer_quote_balance: UpdatedEntityEvents<BalanceV2>,
    pub seller_base_balance: UpdatedEntityEvents<BalanceV2>,
    pub seller_quote_balance: UpdatedEntityEvents<BalanceV2>,
}

impl common_entity::ReplayableEntityChanged for UnFreezeSpotOrderV2AfterChanges {
    fn replayable_events(&self) -> Vec<&common_entity::ReplayableDomainEvent> {
        self.trade
            .replayable_events()
            .into_iter()
            .chain(self.buyer_base_balance.replayable_events())
            .chain(self.buyer_quote_balance.replayable_events())
            .chain(self.seller_base_balance.replayable_events())
            .chain(self.seller_quote_balance.replayable_events())
            .collect()
    }
}

impl UnFreezeSpotOrderV2AfterChanges {
    pub fn preallocated(state: &UnFreezeSpotOrderV2State) -> Self {
        let mut trade_event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
        trade_event
            .field_changes
            .reserve(SpotTradeV3::MAX_FIELD_CHANGES);
        let mut buyer_base_event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
        buyer_base_event
            .field_changes
            .reserve(BalanceV2::MAX_FIELD_CHANGES);
        let mut buyer_quote_event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
        buyer_quote_event
            .field_changes
            .reserve(BalanceV2::MAX_FIELD_CHANGES);
        let mut seller_base_event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
        seller_base_event
            .field_changes
            .reserve(BalanceV2::MAX_FIELD_CHANGES);
        let mut seller_quote_event = ReplayableDomainEvent::new_at(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
        seller_quote_event
            .field_changes
            .reserve(BalanceV2::MAX_FIELD_CHANGES);
        Self {
            trade: UpdatedEntityEvents::from_event_slots(state.trade.clone(), vec![trade_event]),
            buyer_base_balance: UpdatedEntityEvents::from_event_slots(
                state.buyer_base_balance.clone(),
                vec![buyer_base_event],
            ),
            buyer_quote_balance: UpdatedEntityEvents::from_event_slots(
                state.buyer_quote_balance.clone(),
                vec![buyer_quote_event],
            ),
            seller_base_balance: UpdatedEntityEvents::from_event_slots(
                state.seller_base_balance.clone(),
                vec![seller_base_event],
            ),
            seller_quote_balance: UpdatedEntityEvents::from_event_slots(
                state.seller_quote_balance.clone(),
                vec![seller_quote_event],
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum UnFreezeSpotOrderV2Error {
    #[error(transparent)]
    Replay(#[from] common_entity::EntityError),
    #[error("settlement event position overflow")]
    ArithmeticOverflow,
    #[error("trade id must be greater than zero")]
    InvalidTradeId,
    #[error("command trade id does not match the loaded trade")]
    TradeIdMismatch,
    #[error("trade participants must be distinct")]
    SameParticipant,
    #[error("a participant's base and quote balances must belong to the same account")]
    AccountMismatch,
    #[error("balance party or asset does not match the trade")]
    BalanceIdentityMismatch,
    #[error("settlement balance identities must be distinct")]
    DuplicateBalance,
    #[error("settlement command was already applied")]
    DuplicateSettlement,
    #[error(transparent)]
    SettlementAmounts(#[from] SpotTradeSettlementError),
    #[error(transparent)]
    BalanceV2(#[from] BalanceV2Error),
}

#[derive(Debug, Clone, Copy, Default)]
pub struct UnFreeze4SpotOrderV2UseCase;

impl common_entity::UseCaseV3Kernel for UnFreeze4SpotOrderV2UseCase {
    type Command = UnFreezeSpotOrderV2Cmd;
    type StateGiven = UnFreezeSpotOrderV2State;
    type Error = UnFreezeSpotOrderV2Error;
    type StateChanged = UnFreezeSpotOrderV2AfterChanges;

    fn check_command_unchecked(&self, cmd: &LogEntry<Self::Command>) -> Result<(), Self::Error> {
        if cmd.trade_id == 0 {
            return Err(UnFreezeSpotOrderV2Error::InvalidTradeId);
        }
        Ok(())
    }

    fn validate_state_given_unchecked(
        &self,
        cmd: &LogEntry<Self::Command>,
        given_state: &Self::StateGiven,
    ) -> Result<(), Self::Error> {
        let trade = &given_state.trade.comon_trade;
        if given_state.trade.settlement_status == SpotTradeSettlementStatus::Settled {
            return Err(UnFreezeSpotOrderV2Error::DuplicateSettlement);
        }
        if cmd.trade_id != trade.trade_id {
            return Err(UnFreezeSpotOrderV2Error::TradeIdMismatch);
        }
        if trade.taker_party == trade.maker_party {
            return Err(UnFreezeSpotOrderV2Error::SameParticipant);
        }
        let base_asset = u64::from(trade.symbol.base.index());
        let quote_asset = u64::from(trade.symbol.quote.index());
        let (buyer_party, seller_party) = match trade.taker_side {
            OrderSide::Buy => (&trade.taker_party, &trade.maker_party),
            OrderSide::Sell => (&trade.maker_party, &trade.taker_party),
        };
        let balances = [
            (&given_state.buyer_base_balance, buyer_party, base_asset),
            (&given_state.buyer_quote_balance, buyer_party, quote_asset),
            (&given_state.seller_base_balance, seller_party, base_asset),
            (&given_state.seller_quote_balance, seller_party, quote_asset),
        ];
        for (balance, party, asset) in balances {
            if balance.party_id() != party || balance.coin_idx() != asset {
                return Err(UnFreezeSpotOrderV2Error::BalanceIdentityMismatch);
            }
        }
        if given_state.buyer_base_balance.account_id()
            != given_state.buyer_quote_balance.account_id()
            || given_state.seller_base_balance.account_id()
                != given_state.seller_quote_balance.account_id()
        {
            return Err(UnFreezeSpotOrderV2Error::AccountMismatch);
        }
        for left in 0..balances.len() {
            for right in (left + 1)..balances.len() {
                let (a, _, _) = balances[left];
                let (b, _, _) = balances[right];
                if a.account_id() == b.account_id() && a.coin_idx() == b.coin_idx() {
                    return Err(UnFreezeSpotOrderV2Error::DuplicateBalance);
                }
            }
        }
        given_state.trade.settlement_amounts()?;
        Ok(())
    }

    fn compute_state_changed_only_into_unchecked(
        &self,
        cmd: &LogEntry<Self::Command>,
        given_state: &Self::StateGiven,
        state_changed: &mut Self::StateChanged,
    ) -> Result<(), Self::Error> {
        let amounts = given_state.trade.settlement_amounts()?;
        state_changed.trade.reset_events();
        state_changed.buyer_base_balance.reset_events();
        state_changed.buyer_quote_balance.reset_events();
        state_changed.seller_base_balance.reset_events();
        state_changed.seller_quote_balance.reset_events();

        state_changed
            .trade
            .transition_from(
                &given_state.trade,
                LogEntrySequencer::from_metadata_at(
                    cmd.lsn(),
                    0,
                    cmd.logical_ts(),
                    cmd.request_id(),
                    common_entity::PartyId::default(),
                    SpotTradeV3Command::Settle,
                ),
            )
            .map_err(|_| UnFreezeSpotOrderV2Error::DuplicateSettlement)?;
        transition_balance_into(
            &mut state_changed.buyer_base_balance,
            &given_state.buyer_base_balance,
            cmd,
            1,
            BalanceV2Command::CreditAvailable {
                amount: amounts.base_amount,
            },
        )?;
        transition_balance_into(
            &mut state_changed.buyer_quote_balance,
            &given_state.buyer_quote_balance,
            cmd,
            2,
            BalanceV2Command::DebitFrozen {
                amount: amounts.buyer_quote_payment,
            },
        )?;
        transition_balance_into(
            &mut state_changed.seller_base_balance,
            &given_state.seller_base_balance,
            cmd,
            3,
            BalanceV2Command::DebitFrozen {
                amount: amounts.base_amount,
            },
        )?;
        transition_balance_into(
            &mut state_changed.seller_quote_balance,
            &given_state.seller_quote_balance,
            cmd,
            4,
            BalanceV2Command::CreditAvailable {
                amount: amounts.seller_quote_receipt,
            },
        )?;
        Ok(())
    }
}

fn transition_balance_into(
    target: &mut UpdatedEntityEvents<BalanceV2>,
    before: &BalanceV2,
    cmd: &LogEntry<UnFreezeSpotOrderV2Cmd>,
    command_index: u32,
    command: BalanceV2Command,
) -> Result<(), UnFreezeSpotOrderV2Error> {
    target
        .transition_from(
            before,
            LogEntrySequencer::from_metadata_at(
                cmd.lsn(),
                command_index,
                cmd.logical_ts(),
                cmd.request_id(),
                common_entity::PartyId::default(),
                command,
            ),
        )
        .map_err(Into::into)
}
