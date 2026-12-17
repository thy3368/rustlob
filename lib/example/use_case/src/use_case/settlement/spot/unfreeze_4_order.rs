use common_entity::{
    LogEntry, LogEntrySequencer, ReplayableDomainEventV7, UpdatedEntityEvents, UseCaseV3,
};
use example_core_entity::spot::spot_order_v7::SpotOrderV7;
use example_core_entity::{
    BalanceV2, BalanceV2Command, BalanceV2Error, SpotAmountConversionError, SpotOrderStatus,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct UnFreezeSpotOrderV2Cmd {
    pub order_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnFreezeSpotOrderV2State {
    pub order: SpotOrderV7,
    pub balance: BalanceV2,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnFreezeSpotOrderV2AfterChanges<'a> {
    pub balance: UpdatedEntityEvents<'a, BalanceV2>,
}

impl<'a> common_entity::ReplayableEntityChanged for UnFreezeSpotOrderV2AfterChanges<'a> {
    fn replayable_events(
        &self,
    ) -> Vec<&common_entity::ReplayableDomainEventV7<&common_entity::Bump>> {
        self.balance.replayable_events()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum FreezeSpotOrderV2Error {
    #[error("order id must be greater than zero")]
    InvalidOrderId,
    #[error("command order id does not match the loaded order")]
    OrderIdMismatch,
    #[error("only pending orders can be frozen")]
    OrderNotPending,
    #[error("balance party does not match order owner")]
    PartyMismatch,
    #[error("balance asset does not match the order freeze asset")]
    AssetMismatch,
    #[error(transparent)]
    FreezeRequirement(#[from] SpotAmountConversionError),
    #[error(transparent)]
    BalanceV2(#[from] BalanceV2Error),
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Freeze4SpotOrderV2UseCase;

impl common_entity::UseCaseV3Kernel for Freeze4SpotOrderV2UseCase {
    type Command = UnFreezeSpotOrderV2Cmd;
    type StateGiven = UnFreezeSpotOrderV2State;
    type Error = FreezeSpotOrderV2Error;
    type StateChanged<'a> = UnFreezeSpotOrderV2AfterChanges<'a>;

    fn check_command_unchecked(&self, cmd: &LogEntry<Self::Command>) -> Result<(), Self::Error> {
        if cmd.order_id == 0 {
            return Err(FreezeSpotOrderV2Error::InvalidOrderId);
        }
        Ok(())
    }

    fn validate_state_given_unchecked(
        &self,
        cmd: &LogEntry<Self::Command>,
        given_state: &Self::StateGiven,
    ) -> Result<(), Self::Error> {
        let order = given_state.order.order_base();
        if cmd.order_id != order.order_id {
            return Err(FreezeSpotOrderV2Error::OrderIdMismatch);
        }
        if given_state.order.status() != SpotOrderStatus::Pending {
            return Err(FreezeSpotOrderV2Error::OrderNotPending);
        }
        if given_state.balance.party_id() != &order.owner {
            return Err(FreezeSpotOrderV2Error::PartyMismatch);
        }
        let requirement = given_state.order.taker_freeze_amount()?;
        if given_state.balance.coin_idx() != u64::from(requirement.currency().index()) {
            return Err(FreezeSpotOrderV2Error::AssetMismatch);
        }
        Ok(())
    }

    fn compute_state_changed_only_into_unchecked<'a>(
        &self,
        _arena: &'a common_entity::Bump,
        cmd: &LogEntry<Self::Command>,
        given_state: &Self::StateGiven,
        state_changed: &mut Self::StateChanged<'a>,
    ) -> Result<(), Self::Error> {
        let requirement = given_state.order.taker_freeze_amount()?;
        let command = LogEntrySequencer::from_metadata_with_topic(
            0,
            given_state.balance.partition(),
            cmd.lsn(),
            cmd.logical_ts(),
            0,
            common_entity::PartyId::default(),
            BalanceV2Command::Freeze {
                amount: requirement.amount(),
            },
        );
        state_changed.balance.reset_events();
        state_changed
            .balance
            .transition_from(&given_state.balance, command)
            .map_err(Into::into)
    }
}

#[cfg(all(test, feature = "allocation-contract"))]
mod allocation_contract_tests {
    use std::hint::black_box;

    use common_entity::harness::alloc_guard;
    use common_entity::{EntityEventV7, ReplayableEntityChanged, UseCaseV3};
    use example_core_entity::account::coin::Coin;
    use example_core_entity::account::symbol::Symbol;
    use example_core_entity::entity::common::PriceType;
    use example_core_entity::entity::common::common_order::OrderBase;
    use example_core_entity::{OrderSide, OrderTif, PartyId};
    use rust_decimal::Decimal;

    use super::*;

    fn fixture(
        arena: &common_entity::Bump,
    ) -> (
        Freeze4SpotOrderV2UseCase,
        LogEntry<UnFreezeSpotOrderV2Cmd>,
        UnFreezeSpotOrderV2State,
        UnFreezeSpotOrderV2AfterChanges,
    ) {
        let owner = PartyId::new("alice").expect("valid static party id");
        let order = SpotOrderV7::from_record(OrderBase {
            owner: owner.clone(),
            order_id: 42,
            symbol: Symbol::new(1, Coin::BTC, Coin::USDT),
            side: OrderSide::Buy,
            limit_px: Decimal::from(100),
            size: Decimal::ONE,
            orig_size: Decimal::ONE,
            execution: PriceType::Limit,
            tif: OrderTif::Gtc,
            status: SpotOrderStatus::Pending,
            lsn: 10,
            ..OrderBase::default()
        })
        .expect("测试订单应有效");
        let balance = BalanceV2::new(owner, 7, u64::from(Coin::USDT.index()), 150, 0, 10, 1);
        let state = UnFreezeSpotOrderV2State { order, balance };
        let command = LogEntrySequencer::from_metadata_with_topic(
            3,
            4,
            11,
            12,
            13,
            owner,
            UnFreezeSpotOrderV2Cmd { order_id: 42 },
        );
        let event = common_entity::ReplayableDomainEventV7::slot(arena, BalanceV2::FIELD_COUNT);
        let changed = UnFreezeSpotOrderV2AfterChanges {
            balance: UpdatedEntityEvents::from_event_slots(state.balance.clone(), [event]),
        };
        (Freeze4SpotOrderV2UseCase, command, state, changed)
    }

    #[test]
    fn preallocated_state_changed_is_reusable_and_zero_allocation() {
        let arena = &common_entity::Bump::new();
        let (use_case, command, state, mut changed) = fixture(arena);
        use_case.check_command(&command).expect("command 应有效");
        use_case
            .validate_state_given(&command, &state)
            .expect("state 应有效");

        for _ in 0..2 {
            alloc_guard::reset();
            alloc_guard::enable();
            let result = use_case.compute_state_changed_only_into(
                arena,
                black_box(&command),
                black_box(&state),
                black_box(&mut changed),
            );
            alloc_guard::disable();
            result.expect("原地冻结应成功");
        }

        assert_eq!(changed.balance.after().available(), Decimal::from(50));
        assert_eq!(changed.balance.after().frozen(), Decimal::from(100));
        assert_eq!(changed.replayable_events().len(), 1);
        assert_eq!(changed.balance.events()[0].lsn, command.lsn());
        assert_eq!(changed.balance.events()[0].logical_ts, command.logical_ts());
    }

    #[test]
    fn unfreeze_order_kernel_reports_zero_allocations() {
        let arena = &common_entity::Bump::new();
        let (use_case, command, state, mut changed) = fixture(arena);
        use_case.check_command(&command).expect("command 应有效");
        use_case
            .validate_state_given(&command, &state)
            .expect("state 应有效");

        alloc_guard::reset();
        alloc_guard::enable();
        let result = common_entity::UseCaseV3Kernel::compute_state_changed_only_into_unchecked(
            &use_case,
            arena,
            black_box(&command),
            black_box(&state),
            black_box(&mut changed),
        );
        let (allocations, bytes) = alloc_guard::snapshot();
        alloc_guard::disable();

        assert_eq!(
            allocations, 0,
            "UnFreezeSpotOrderV2UseCase: {allocations} 次分配，新增 {bytes} 字节"
        );
        assert_eq!(
            bytes, 0,
            "UnFreezeSpotOrderV2UseCase: {allocations} 次分配，新增 {bytes} 字节"
        );
        result.expect("有效 Pending 订单的 unfreeze 应成功");
        assert_eq!(changed.balance.after().available(), Decimal::from(50));
    }
}
