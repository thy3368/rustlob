//! 新增 FsmKernelV4 实体或命令时，在此补充成功与业务拒绝用例。
use common_entity::LogEntrySequencer;
use common_entity::fsm_v4::FsmV4;
use common_entity::harness::alloc_guard::Guard;
use example_core_entity::account::coin::Coin;
use example_core_entity::account::spot_account_v2::*;
use example_core_entity::account::symbol::Symbol;
use example_core_entity::common::OrderBase;
use example_core_entity::perp::fund::user_funding::*;
use example_core_entity::perp::trade::perp_order_v3::compute_match;
use example_core_entity::perp::trade::position_v4::*;
use example_core_entity::spot::spot_trade_v3::*;
use example_core_entity::*;
use rust_decimal::Decimal;
use rust_decimal_macros::dec;

#[global_allocator]
static GLOBAL: Guard = Guard;

#[test]
fn allocation_guard_is_installed() {
    common_entity::harness::alloc_guard::AllocationProbe::assert_installed();
}

fn party() -> PartyId {
    PartyId::new("taker").unwrap()
}
fn symbol() -> Symbol {
    Symbol::new(1, Coin::BTC, Coin::USDT)
}

#[track_caller]
fn transition<E: FsmV4>(before: &E, command: E::Command) -> Result<E, E::Error> {
    let command = LogEntrySequencer::from_metadata(11, 99, 0, party(), command);
    let arena = common_entity::Bump::with_capacity(8192);
    common_entity::assert_zero_alloc!({ before.transition(command, &arena) })
        .map(|(after, _)| after)
}

mod balances {
    use BalanceV2Command::*;
    use BalanceV2Error::*;

    use super::*;
    fn balance() -> BalanceV2 {
        BalanceV2::new(party(), 1, 2, 10, 5, 1, 1)
    }
    #[test]
    fn freeze() {
        let after = transition(&balance(), Freeze { amount: dec!(1) }).unwrap();
        assert_eq!((after.available(), after.frozen()), (dec!(9), dec!(6)));
        assert_eq!(
            transition(&balance(), Freeze { amount: dec!(11) }),
            Err(InsufficientAvailableBalance)
        );
    }
    #[test]
    fn unfreeze_and_pay() {
        let after = transition(
            &balance(),
            UnfreezeAndPay {
                unfreeze_amount: dec!(3),
                payment_amount: dec!(2),
            },
        )
        .unwrap();
        assert_eq!((after.available(), after.frozen()), (dec!(13), dec!(0)));
        assert_eq!(
            transition(
                &balance(),
                UnfreezeAndPay {
                    unfreeze_amount: dec!(3),
                    payment_amount: dec!(3)
                }
            ),
            Err(InsufficientFrozenBalance)
        );
    }
    #[test]
    fn debit_frozen() {
        let after = transition(&balance(), DebitFrozen { amount: dec!(5) }).unwrap();
        assert_eq!((after.available(), after.frozen()), (dec!(10), dec!(0)));
        assert_eq!(
            transition(&balance(), DebitFrozen { amount: dec!(6) }),
            Err(InsufficientFrozenBalance)
        );
    }
    #[test]
    fn credit_available() {
        let after = transition(&balance(), CreditAvailable { amount: dec!(2) }).unwrap();
        assert_eq!((after.available(), after.frozen()), (dec!(12), dec!(5)));
        assert_eq!(
            transition(&balance(), CreditAvailable { amount: dec!(0) }),
            Err(InvalidAmount)
        );
    }
    #[test]
    fn debit_available() {
        let after = transition(&balance(), DebitAvailable { amount: dec!(10) }).unwrap();
        assert_eq!((after.available(), after.frozen()), (dec!(0), dec!(5)));
        assert_eq!(
            transition(&balance(), DebitAvailable { amount: dec!(11) }),
            Err(InsufficientAvailableBalance)
        );
    }
    #[test]
    fn close() {
        let empty = BalanceV2::new(party(), 1, 2, 0, 0, 1, 1);
        assert_eq!(
            transition(&empty, Close).unwrap().status(),
            BalanceV2Status::Closed
        );
        assert_eq!(
            transition(&balance(), Close),
            Err(CannotCloseNonZeroBalance)
        );
    }
    #[test]
    fn ledger_balance_applied() {
        let before = balance();
        let after = transition(&before, CreditAvailable { amount: dec!(2) }).unwrap();
        let ledger = BalanceLedgerV3::new(1, &before, dec!(2), 1).unwrap();
        let apply = || BalanceLedgerV3Event::BalanceApplied {
            balance_before: before,
            balance_after: after,
            applied_at: 0,
            lsn: 0,
        };
        let applied = transition(&ledger, apply()).unwrap();
        assert_eq!(applied.state(), Ok(BalanceLedgerV3State::Applied));
        assert_eq!(applied.after_available, Some(dec!(12)));
        assert_eq!(
            transition(&applied, apply()),
            Err(BalanceLedgerV3Error::AlreadyApplied)
        );
    }
}
fn account(status: AccountStatus) -> SpotAccount {
    SpotAccount::new(1, party(), status, 1, 1)
}
#[test]
fn account_freeze() {
    let event = || SpotAccountEvent::FreezeForRisk;
    let state = AccountStatus::Frozen;
    assert_eq!(
        transition(&account(AccountStatus::Active), event())
            .unwrap()
            .status(),
        state
    );
    assert_eq!(
        transition(&account(state), event()),
        Err(SpotAccountError::InvalidTransition {
            state,
            event: event()
        })
    );
}
#[test]
fn account_unfreeze() {
    let event = || SpotAccountEvent::UnfreezeFromRisk;
    let state = AccountStatus::Active;
    assert_eq!(
        transition(&account(AccountStatus::Frozen), event())
            .unwrap()
            .status(),
        state
    );
    assert_eq!(
        transition(&account(state), event()),
        Err(SpotAccountError::InvalidTransition {
            state,
            event: event()
        })
    );
}
fn order() -> OrderBase {
    OrderBase {
        owner: party(),
        order_id: 1,
        symbol: symbol(),
        side: OrderSide::Buy,
        limit_px: dec!(100),
        size: dec!(10),
        orig_size: dec!(10),
        tif: OrderTif::Gtc,
        status: SpotOrderStatus::Open,
        created_at: 1,
        updated_at: 1,
        lsn: 1,
        ..OrderBase::default()
    }
}
mod spot_orders {
    use SpotOrderV7Command::*;

    use super::*;
    fn pending() -> SpotOrderV7 {
        SpotOrderV7::single(OrderBase {
            buy_quote_fee_reserve_bps: 100,
            ..order()
        })
    }
    fn open() -> SpotOrderV7 {
        transition(&pending(), Freeze).unwrap()
    }
    fn rejected(before: &SpotOrderV7, command: SpotOrderV7Command, message: &str) {
        assert_eq!(
            transition(before, command).unwrap_err().to_string(),
            message
        );
    }
    #[test]
    fn create() {
        // 新建走构造入口，已有实体只能拒绝 Create。
        let create = || {
            Create(LogEntrySequencer::from_metadata(
                1,
                1,
                0,
                party(),
                PlaceSpotOrderPipelineV2Cmd {
                    party_id: party(),
                    order_id: 1,
                    symbol: symbol(),
                    side: OrderSide::Buy,
                    price: dec!(100),
                    size: dec!(10),
                    order_type: OrderType::Limit { tif: OrderTif::Gtc },
                    relation: OrderGroupRelation::Standalone,
                    cloid: None,
                    fee_bps: 100,
                },
            ))
        };
        let first = SpotOrderV7::create(create()).unwrap();
        assert_eq!(first.status(), SpotOrderStatus::Pending);
        rejected(
            &first,
            create(),
            "create cannot be applied to an existing order",
        );
    }
    #[test]
    fn freeze() {
        let after = open();
        assert_eq!(after.status(), SpotOrderStatus::Open);
        assert_eq!(after.order_base().buy_quote_principal_frozen, dec!(1000));
        rejected(&after, Freeze, "order is not pending");
        let large = SpotOrderV7::single(OrderBase {
            limit_px: Decimal::MAX,
            ..order()
        });
        rejected(
            &large,
            Freeze,
            "arithmetic overflow while deriving spot freeze requirement",
        );
    }
    #[test]
    fn match_as_maker() {
        let fill = |filled_size| MatchedAsMaker {
            filled_size,
            quote_notional: dec!(200),
            quote_fee: dec!(1),
        };
        let after = transition(&open(), fill(dec!(2))).unwrap();
        assert_eq!(after.status(), SpotOrderStatus::PartiallyFilled);
        assert_eq!(after.order_base().size, dec!(8));
        rejected(&open(), fill(dec!(11)), "invalid match facts");
    }
    #[test]
    fn match_as_taker() {
        let fill = |filled_size| MatchedAsTaker {
            filled_size,
            quote_notional: dec!(200),
            quote_fee: dec!(1),
        };
        let after = transition(&open(), fill(dec!(2))).unwrap();
        assert_eq!(after.status(), SpotOrderStatus::PartiallyFilled);
        assert_eq!(after.order_base().size, dec!(8));
        rejected(&open(), fill(dec!(11)), "invalid match facts");
    }
    #[test]
    fn rejected_as_taker() {
        let alo = SpotOrderV7::single(OrderBase {
            tif: OrderTif::Alo,
            ..order()
        });
        let active = transition(&alo, Freeze).unwrap();
        assert_eq!(
            transition(&active, RejectedAsTaker).unwrap().status(),
            SpotOrderStatus::Rejected
        );
        rejected(
            &open(),
            RejectedAsTaker,
            "order cannot be rejected as ALO taker",
        );
    }
    #[test]
    fn modify() {
        let modify = |price| Modify {
            price,
            size: dec!(12),
            tif: None,
            cloid: None,
        };
        let after = transition(&open(), modify(dec!(120))).unwrap();
        assert_eq!(after.order_base().limit_px, dec!(120));
        rejected(&open(), modify(dec!(0)), "invalid modified order");
    }
    #[test]
    fn cancel() {
        let after = transition(&open(), Cancel).unwrap();
        assert_eq!(after.status(), SpotOrderStatus::Canceled);
        rejected(&after, Cancel, "order is terminal");
    }
}

fn taker() -> PerpOrderV3 {
    PerpOrderV3 {
        comon_order: order(),
        reduce_only: false,
        is_liquidation: false,
    }
}
fn maker(id: u64) -> PerpOrderV3 {
    PerpOrderV3 {
        comon_order: OrderBase {
            owner: PartyId::new("maker").unwrap(),
            order_id: id,
            side: OrderSide::Sell,
            size: dec!(3),
            orig_size: dec!(3),
            limit_px: dec!(99.5),
            ..order()
        },
        ..taker()
    }
}
fn input() -> MatchPerpOrderV3Input {
    MatchPerpOrderV3Input {
        match_id: 7,
        maker_fee_rate: dec!(0.001),
        taker_fee_rate: dec!(0.002),
        timestamp: 99,
    }
}
fn trade() -> PerpTradeV3 {
    let (_, out) = compute_match(&taker(), vec![maker(2)], input(), 11).unwrap();
    out.into_parts().2[0]
}
#[test]
fn perp_match() {
    let command = |match_id| PerpOrderV3Event::Match {
        makers: vec![maker(2), maker(3)],
        input: MatchPerpOrderV3Input {
            match_id,
            ..input()
        },
        timestamp: 0,
        lsn: 0,
    };
    let after = transition(&taker(), command(7)).unwrap();
    assert_eq!(after.comon_order.status, SpotOrderStatus::PartiallyFilled);
    assert_eq!(after.comon_order.size, dec!(4));
    let (expected, out) = compute_match(&taker(), vec![maker(2), maker(3)], input(), 11).unwrap();
    assert_eq!(after, expected);
    let (_, makers, trades) = out.into_parts();
    assert_eq!(makers[1].comon_order.status, SpotOrderStatus::Filled);
    assert_eq!(trades.len(), 2);
    assert_eq!(trades[1].trade_base.trade_id, 7000002);
    assert_eq!(trades[1].trade_base.maker_fee, dec!(0.2985));
    assert_eq!(trades[1].trade_base.taker_fee, dec!(0.597));
    assert_eq!(
        transition(&taker(), command(0)),
        Err(PerpOrderV3Error::InvalidFeeRate)
    );
    assert_eq!(
        transition(&taker(), command(u64::MAX)),
        Err(PerpOrderV3Error::ArithmeticOverflow)
    );
}
#[test]
fn perp_replace_or_fill() {
    let command = |size| PerpOrderV3Event::ReplaceOrFill {
        price: dec!(101),
        size,
        makers: vec![maker(2), maker(3)],
        input: input(),
        timestamp: 0,
        lsn: 0,
    };
    let after = transition(&taker(), command(dec!(5))).unwrap();
    assert_eq!(after.comon_order.status, SpotOrderStatus::Filled);
    assert_eq!(after.comon_order.orig_size, dec!(5));
    assert_eq!(after.comon_order.size, dec!(0));
    assert_eq!(
        transition(&taker(), command(dec!(0))),
        Err(PerpOrderV3Error::InvalidModification)
    );
}
#[test]
fn perp_modify() {
    let command = |price| PerpOrderV3Event::Modify {
        price,
        size: dec!(6),
        timestamp: 0,
        lsn: 0,
    };
    assert_eq!(
        transition(&taker(), command(dec!(110)))
            .unwrap()
            .comon_order
            .limit_px,
        dec!(110)
    );
    assert_eq!(
        transition(&taker(), command(dec!(0))),
        Err(PerpOrderV3Error::InvalidModification)
    );
}
#[test]
fn perp_cancel() {
    let cancel = || PerpOrderV3Event::Cancel {
        timestamp: 0,
        lsn: 0,
    };
    let after = transition(&taker(), cancel()).unwrap();
    assert_eq!(after.comon_order.status, SpotOrderStatus::Canceled);
    assert_eq!(
        transition(&after, cancel()),
        Err(PerpOrderV3Error::Terminal)
    );
}
#[test]
fn spot_trade_settle() {
    let before = SpotTradeV3 {
        comon_trade: trade().trade_base,
        settlement_status: SpotTradeSettlementStatus::Unsettled,
        lsn: 1,
        command_index: 0,
    };
    let after = transition(&before, SpotTradeV3Command::Settle).unwrap();
    assert_eq!(after.settlement_status, SpotTradeSettlementStatus::Settled);
    assert_eq!(
        transition(&after, SpotTradeV3Command::Settle),
        Err(SpotTradeStateError::AlreadySettled)
    );
}
#[test]
fn perp_trade_settle() {
    let settle = || PerpTradeV3Event::Settle {
        taker_start_position: dec!(1),
        maker_start_position: dec!(0),
        taker_closed_pnl: dec!(0),
        maker_closed_pnl: dec!(0),
        timestamp: 0,
        lsn: 0,
    };
    let after = transition(&trade(), settle()).unwrap();
    assert_eq!(after.state, PerpTradeV3State::Settled);
    assert_eq!(after.taker_start_position, dec!(1));
    assert_eq!(
        transition(&after, settle()),
        Err(PerpTradeV3Error::AlreadySettled)
    );
}
fn funding(owner: PartyId) -> UserFunding {
    UserFunding::new(
        1,
        owner,
        symbol(),
        dec!(-0.5),
        dec!(3),
        FundingRate::new(dec!(0.0001)).unwrap(),
        None,
        1,
        1,
    )
}
#[test]
fn user_funding_settle() {
    let settle = || UserFundingEvent::Settle {
        settled_at: 0,
        lsn: 0,
    };
    let after = transition(&funding(party()), settle()).unwrap();
    assert_eq!(after.state(), UserFundingState::Settled);
    assert_eq!(
        transition(&after, settle()),
        Err(UserFundingError::AlreadySettled)
    );
}
mod position_v3 {
    use PerpPositionV3Error::*;
    use PerpPositionV3Event::*;

    use super::*;
    fn empty() -> PerpPositionV3 {
        PerpPositionV3::empty(1, party(), Coin::BTC)
    }
    fn fill(trade: PerpTradeV3) -> PerpPositionV3Event {
        TradeFilled {
            trade,
            logical_ts: 0,
            lsn: 0,
        }
    }
    fn open() -> PerpPositionV3 {
        transition(&empty(), fill(trade())).unwrap()
    }
    #[test]
    fn trade_filled() {
        let long = open();
        assert_eq!(long.signed_size(), dec!(3));
        assert_eq!(long.cum_fee(), dec!(0.597));
        let short = transition(
            &PerpPositionV3::empty(2, PartyId::new("maker").unwrap(), Coin::BTC),
            fill(trade()),
        )
        .unwrap();
        assert_eq!(short.signed_size(), dec!(-3));
        assert_eq!(short.cum_fee(), dec!(0.2985));
        let mut sell = trade();
        sell.trade_base.taker_side = OrderSide::Sell;
        sell.trade_base.price = dec!(101);
        let flat = transition(&long, fill(sell)).unwrap();
        assert!(flat.is_flat());
        assert_eq!(flat.realized_pnl(), dec!(4.5));
        sell.trade_base.size = dec!(0);
        assert_eq!(transition(&long, fill(sell)), Err(InvalidQuantity));
    }
    #[test]
    fn funding_settled() {
        let command = |owner| FundingSettled {
            payment: funding(owner),
            logical_ts: 0,
            lsn: 0,
        };
        let after = transition(&open(), command(party())).unwrap();
        assert_eq!(after.cum_funding().since_open, dec!(-0.5));
        assert_eq!(
            transition(&open(), command(PartyId::new("other").unwrap())),
            Err(FundingUserMismatch)
        );
    }
    #[test]
    fn funding_amount_settled() {
        let command = |coin| FundingAmountSettled {
            party_id: party(),
            coin,
            signed_amount: dec!(1),
            logical_ts: 0,
            lsn: 0,
        };
        let after = transition(&open(), command(Coin::BTC)).unwrap();
        assert_eq!(after.cum_funding().all_time, dec!(1));
        assert_eq!(
            transition(&open(), command(Coin::USDT)),
            Err(FundingCoinMismatch)
        );
    }
    #[test]
    fn leverage_updated() {
        let command = |leverage| LeverageUpdated {
            leverage,
            margin_mode: MarginModeV3::Cross,
            logical_ts: 0,
            lsn: 0,
        };
        assert_eq!(
            transition(&open(), command(dec!(3))).unwrap().leverage(),
            dec!(3)
        );
        assert_eq!(transition(&open(), command(dec!(0))), Err(InvalidLeverage));
    }
    #[test]
    fn isolated_margin_adjusted() {
        let before = PerpPositionV3::new(
            1,
            party(),
            Coin::BTC,
            dec!(1),
            dec!(100),
            dec!(2),
            MarginModeV3::Isolated,
            Some(dec!(50)),
            dec!(0),
            Default::default(),
            dec!(0),
            1,
        )
        .unwrap();
        let command = |delta| IsolatedMarginAdjusted {
            delta,
            logical_ts: 0,
            lsn: 0,
        };
        assert_eq!(
            transition(&before, command(dec!(-50)))
                .unwrap()
                .isolated_margin(),
            Some(dec!(0))
        );
        assert_eq!(
            transition(&before, command(dec!(-51))),
            Err(InvalidIsolatedMargin)
        );
    }
}
mod position_v4 {
    use PositionEvent::*;

    use super::*;
    fn empty() -> PositionV4 {
        PositionV4::empty(1, 1, Coin::BTC)
    }
    fn fill(signed_quantity: Decimal) -> PositionEvent {
        TradeFilled {
            fill: PositionFill {
                signed_quantity,
                price: dec!(100),
                source: FillSource::Regular,
            },
            logical_ts: 0,
            lsn: 0,
        }
    }
    fn open() -> PositionV4 {
        transition(&empty(), fill(dec!(1))).unwrap()
    }
    fn leverage(value: u8) -> PositionEvent {
        LeverageUpdated {
            leverage: Leverage {
                value,
                leverage_type: MarginMode::Isolated,
                raw_usd: Some(dec!(50)),
            },
            logical_ts: 0,
            lsn: 0,
        }
    }
    #[test]
    fn trade_filled() {
        assert_eq!(open().signed_size(), dec!(1));
        assert_eq!(
            transition(&empty(), fill(dec!(0))),
            Err(PositionError::InvalidQuantity)
        );
    }
    #[test]
    fn funding_settled() {
        let command = || FundingSettled {
            signed_amount: dec!(-1),
            logical_ts: 0,
            lsn: 0,
        };
        assert_eq!(
            transition(&open(), command())
                .unwrap()
                .cum_funding()
                .since_open,
            dec!(-1)
        );
        assert_eq!(
            transition(&empty(), command()),
            Err(PositionError::InvalidState)
        );
    }
    #[test]
    fn leverage_updated() {
        assert_eq!(
            transition(&open(), leverage(2)).unwrap().leverage().value,
            2
        );
        assert_eq!(
            transition(&open(), leverage(0)),
            Err(PositionError::InvalidLeverage)
        );
    }
    #[test]
    fn isolated_margin_adjusted() {
        let before = transition(&open(), leverage(2)).unwrap();
        let command = |delta| IsolatedMarginAdjusted {
            delta,
            logical_ts: 0,
            lsn: 0,
        };
        assert_eq!(
            transition(&before, command(dec!(5)))
                .unwrap()
                .leverage()
                .raw_usd,
            Some(dec!(55))
        );
        assert_eq!(
            transition(&before, command(dec!(-51))),
            Err(PositionError::InvalidIsolatedMargin)
        );
    }
}

#[cfg(feature = "work-contract")]
#[test]
fn perp_match_counts_validation_and_execution_visits() {
    use common_entity::harness::work_guard::WorkProbe;
    for size in [1, 2, 4, 16, 128] {
        let makers = (2..2 + size).map(maker).collect();
        let (result, work) = WorkProbe::measure(|| compute_match(&taker(), makers, input(), 11));
        let (_, outcome) = result.unwrap();
        assert_eq!(outcome.into_parts().2.len() as u64, size.min(4));
        let visits = size + size.min(4);
        assert_eq!(work.iterations, visits);
        assert_eq!(work.records_scanned, visits);
        work.check_max_iterations(visits).unwrap();
        assert!(work.check_max_iterations(visits - 1).is_err());
    }
}

#[test]
fn maximum_operator_and_cloid_payloads() {
    use common_entity::{Bump, Cloid};
    let arena = Bump::with_capacity(8192);
    let old = PartyId::new(&"a".repeat(PartyId::MAX_LEN)).unwrap();
    let new = PartyId::new(&"b".repeat(PartyId::MAX_LEN)).unwrap();
    let account = SpotAccount::new(1, old, AccountStatus::Active, 1, 1);
    let cmd = LogEntrySequencer::from_metadata(11, 99, 0, new, SpotAccountEvent::FreezeForRisk);
    let (_, event) =
        common_entity::assert_zero_alloc!({ account.transition(cmd, &arena) }).unwrap();
    assert_eq!(event.payload_capacity(), 84);
    assert_eq!(event.payload().len(), 84);
    assert_eq!(
        event.field(4).unwrap().str_values().unwrap(),
        (Some(old.as_str()), Some(new.as_str()))
    );

    let pending = SpotOrderV7::single(OrderBase {
        buy_quote_fee_reserve_bps: 100,
        cloid: Some(Cloid::from_bytes([1; 16])),
        ..order()
    });
    let open = transition(&pending, SpotOrderV7Command::Freeze).unwrap();
    let cmd = LogEntrySequencer::from_metadata(
        12,
        100,
        0,
        party(),
        SpotOrderV7Command::Modify {
            price: dec!(120),
            size: dec!(12),
            tif: None,
            cloid: Some(Cloid::from_bytes([2; 16])),
        },
    );
    let (after, event) =
        common_entity::assert_zero_alloc!({ open.transition(cmd, &arena) }).unwrap();
    assert_eq!(event.payload_capacity(), 192);
    assert_eq!(event.payload().len(), 192);
    assert_eq!(
        event.field(26).unwrap().bytes_values().unwrap(),
        (Some([1; 16].as_slice()), Some([2; 16].as_slice()))
    );
    assert_eq!(after.order_base().cloid, Some(Cloid::from_bytes([2; 16])));
}
