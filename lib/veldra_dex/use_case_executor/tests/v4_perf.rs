use std::collections::BTreeMap;
use std::hint::black_box;
use std::time::Instant;

use ::common_entity::harness::alloc_guard::{AllocationProbe, Guard};
use ::common_entity::{
    Bump, LogEntry, LogEntrySequencer, StateSinkV4, StateSourceV4, UseCaseV4, UseCaseV4Kernel,
    execute_use_case_v4,
};
use example_core_entity::account::coin::Coin;
use example_core_entity::account::symbol::Symbol;
use example_core_entity::entity::common::common_trade::TradeBase;
use example_core_entity::entity::common::order_primitives::{
    OrderGroupRelation, OrderSide, OrderTif, OrderType,
};
use example_core_entity::spot::{SpotTradeSettlementStatus, SpotTradeV3};
use example_core_entity::{BalanceV2, PartyId};
use example_core_use_case::*;
use example_outbound_adapter::database::State4BuildBlock;
use lob_repo_v2::imp::lob_btree::LocalLobBtree;
use rust_decimal::Decimal;
use use_case_executor::trading::spot::v3::build_spot_block_executor_v3::*;

#[global_allocator]
static GLOBAL: Guard = Guard;
fn party(name: &str) -> PartyId {
    PartyId::new(name).unwrap()
}
fn log<T>(payload: T) -> LogEntry<T> {
    LogEntrySequencer::from_metadata_with_topic_at(1, 2, 100, 0, 200, 0, party("alice"), payload)
}

fn balance(owner: PartyId, account_id: u64, coin: Coin, available: i64, frozen: i64) -> BalanceV2 {
    BalanceV2::new(
        owner,
        account_id,
        u64::from(coin.index()),
        available,
        frozen,
        10,
        1,
    )
}
struct Source<'s, S>(&'s S);
impl<K: UseCaseV4, S: Clone + Sync> StateSourceV4<K> for Source<'_, S>
where
    K: UseCaseV4Kernel<StateGiven = S>,
{
    type Error = std::fmt::Error;
    fn load_given_state(&self, _: &LogEntry<K::Command>) -> Result<S, Self::Error> {
        Ok(self.0.clone())
    }
}
struct Sink;
impl<K: UseCaseV4> StateSinkV4<K> for Sink {
    type Error = std::fmt::Error;
    fn replay(&mut self, v: &K::StateChanged<'_>) -> Result<(), Self::Error> {
        black_box(v);
        Ok(())
    }
}
// 计时仅包围单次调用，堆计数和 Arena 差值覆盖整个采样窗口。
fn sample(arena: &Bump, name: &str, mut run: impl FnMut() -> usize) {
    for _ in 0..500 {
        run();
    }
    let mut peak = 0;
    let mut ns = [0u128; 10000];
    let cap = arena.chunk_capacity();
    let bytes = arena.allocated_bytes();
    let (_, stats) = AllocationProbe::measure(|| {
        for n in &mut ns {
            let start = arena.chunk_capacity();
            let t = Instant::now();
            let remaining = run();
            *n = t.elapsed().as_nanos();
            peak = peak.max(start - remaining);
        }
    });
    assert_eq!(arena.allocated_bytes(), bytes);
    ns.sort_unstable();
    println!(
        "perf {name} {} {} {} {} {} {} {} {} {} {}",
        ns[4999],
        ns[9899],
        stats.alloc_count,
        stats.alloc_bytes,
        stats.realloc_count,
        stats.realloc_bytes,
        stats.dealloc_count,
        stats.dealloc_bytes,
        cap - arena.chunk_capacity(),
        peak
    );
}
fn run<K: UseCaseV4>(name: &str, k: K, cmd: LogEntry<K::Command>, state: K::StateGiven)
where
    K::StateGiven: Clone + Sync,
    K::Error: std::fmt::Debug,
{
    let arena = &Bump::with_capacity(256 << 20);
    sample(arena, &format!("{name}-use-case"), || {
        let out = k
            .compute_state_changed(arena, black_box(&cmd), black_box(&state))
            .unwrap();
        black_box(&out);
        arena.chunk_capacity()
    });
    sample(arena, &format!("{name}-executor"), || {
        let out = execute_use_case_v4(arena, &k, &cmd, &Source(&state), &mut Sink).unwrap();
        black_box(&out);
        arena.chunk_capacity()
    });
}
#[test]
#[ignore]
fn profile() {
    AllocationProbe::assert_installed();
    println!(
        "场景 P50_ns P99_ns 分配次数 分配字节 重分配次数 重分配新增字节 释放次数 释放字节 Arena字节 单次峰值"
    );
    profile_fsm();
    // Given 账户有 100 USDT。
    let cmd = log(DepositQuoteCmd {
        party_id: "alice".into(),
        amount: 10,
    });
    let state = DepositQuoteState {
        quote_balance: balance(party("alice"), 7, Coin::USDT, 100, 0),
    };
    run("deposit", DepositQuoteUseCase, cmd, state);
    // Given 双方已冻结 100 USDT 和 1 BTC。
    let buyer = party("buyer");
    let seller = party("seller");
    let trade = SpotTradeV3 {
        comon_trade: TradeBase {
            trade_id: 42,
            symbol: Symbol::new(1, Coin::BTC, Coin::USDT),
            taker_party: buyer,
            maker_party: seller,
            taker_order_id: 1,
            maker_order_id: 2,
            taker_side: OrderSide::Buy,
            price: Decimal::from(100),
            size: Decimal::ONE,
            taker_fee: Decimal::ZERO,
            maker_fee: Decimal::ZERO,
            created_at: 10,
            updated_at: 10,
            version: 1,
        },
        settlement_status: SpotTradeSettlementStatus::Unsettled,
        lsn: 1,
        command_index: 0,
    };
    let state = UnFreezeSpotOrderV2State {
        trade,
        buyer_base_balance: balance(buyer, 7, Coin::BTC, 0, 0),
        buyer_quote_balance: balance(buyer, 7, Coin::USDT, 0, 100),
        seller_base_balance: balance(seller, 8, Coin::BTC, 0, 1),
        seller_quote_balance: balance(seller, 8, Coin::USDT, 0, 0),
    };
    let cmd = log(UnFreezeSpotOrderV2Cmd { trade_id: 42 });
    run("settle", UnFreeze4SpotOrderV2UseCase, cmd, state);
    let (cmd, state, initial, commands) = place_fixture();
    run("place", PlaceSpotOrderPipelineV2UseCase, cmd, state);
    let arena = &Bump::with_capacity(256 << 20);
    sample(arena, "block", || {
        let result = build_block_spot_v3(arena, &commands, &mut initial.clone()).unwrap();
        assert!(
            result
                .command_results
                .iter()
                .all(|r| matches!(r, SpotBlockCommandExecutionV3::Place { result: Ok(_), .. }))
        );
        black_box(&result);
        arena.chunk_capacity()
    });
}

fn place_fixture() -> (
    LogEntry<PlaceSpotOrderPipelineV2Cmd>,
    PlaceSpotOrderPipelineV2State,
    State4BuildBlock,
    [LogEntry<SpotBlockCommandV2>; 2],
) {
    // Given 账户可用 200 USDT 且没有对手单。
    let owner = party("alice");
    let symbol = Symbol::new(1, Coin::BTC, Coin::USDT);
    let cmd = log(PlaceSpotOrderPipelineV2Cmd {
        party_id: owner,
        order_id: 8,
        symbol,
        side: OrderSide::Buy,
        price: Decimal::from(100),
        size: Decimal::ONE,
        order_type: OrderType::Limit { tif: OrderTif::Gtc },
        relation: OrderGroupRelation::Standalone,
        cloid: None,
        fee_bps: 0,
    });
    let state = PlaceSpotOrderPipelineV2State {
        maker_orders: vec![],
        base_balances: BTreeMap::from([(owner, balance(owner, 7, Coin::BTC, 0, 0))]),
        quote_balances: BTreeMap::from([(owner, balance(owner, 7, Coin::USDT, 200, 0))]),
        trade_id_start: 100,
        maker_fee_bps: 0,
        taker_fee_bps: 0,
    };
    let initial = State4BuildBlock {
        next_trade_id: 100,
        maker_fee_bps: 0,
        taker_fee_bps: 0,
        spot_symbol_lob: BTreeMap::from([(symbol, LocalLobBtree::new(symbol))]),
        user_symbol_quote_balance: BTreeMap::from([(
            (owner, symbol),
            state.quote_balances[&owner],
        )]),
        user_symbol_base_balance: BTreeMap::from([((owner, symbol), state.base_balances[&owner])]),
        user_symbol_orders: Default::default(),
        user_symbol_trades: Default::default(),
    };
    let commands = [1, 2].map(|i| {
        let mut p = cmd.payload().clone();
        p.order_id = i;
        LogEntrySequencer::from_metadata_with_topic_at(
            1,
            2,
            100 + i,
            0,
            200 + i,
            0,
            owner,
            SpotBlockCommandV2::Place(p),
        )
    });
    (cmd, state, initial, commands)
}
#[test]
fn block_keeps_each_snapshot_and_discards_failed_candidate() {
    let (_, _, mut state, commands) = place_fixture();
    let arena = &Bump::with_capacity(131072);
    let block = build_block_spot_v3(arena, &commands, &mut state).unwrap();
    assert_eq!(block.command_results.len(), 2);
    for (item, id) in block.command_results.iter().zip([1, 2]) {
        let SpotBlockCommandExecutionV3::Place {
            result:
                Ok(PlaceSpotOrderPipelineV2Changes::Resting {
                    created_order,
                    frozen,
                }),
            ..
        } = item
        else {
            panic!("预期挂单")
        };
        assert_eq!(created_order.after().order_base().order_id, id);
        assert_eq!(created_order.order.events()[0].lsn, 100 + id);
        assert_eq!(frozen.balance.after().frozen(), Decimal::from(100 * id));
    }
    let committed = state.clone();
    let failures = build_block_spot_v3(arena, &commands, &mut state).unwrap();
    assert!(
        failures
            .command_results
            .iter()
            .all(|r| matches!(r, SpotBlockCommandExecutionV3::Place { result: Err(_), .. }))
    );
    assert_eq!(committed, state);
}

fn profile_fsm() {
    use ::common_entity::fsm_v4::FsmV4;
    use example_core_entity::{
        BalanceV2Command, PerpOrderV3, PerpOrderV3Event, SpotOrderV7, SpotOrderV7Command,
    };
    let arena = &Bump::with_capacity(64 << 20);
    let balance = balance(party("alice"), 7, Coin::USDT, 100, 0);
    let credit = log(BalanceV2Command::CreditAvailable {
        amount: Decimal::ONE,
    });
    sample(arena, "fsm-balance", || {
        let _result = black_box(
            black_box(&balance)
                .transition(black_box(credit.clone()), arena)
                .unwrap(),
        );
        arena.chunk_capacity()
    });
    let (cmd, _, _, _) = place_fixture();
    let pending = SpotOrderV7::create(SpotOrderV7Command::Create(cmd)).unwrap();
    let freeze = log(SpotOrderV7Command::Freeze);
    sample(arena, "fsm-spot", || {
        let _result = black_box(
            black_box(&pending)
                .transition(black_box(freeze.clone()), arena)
                .unwrap(),
        );
        arena.chunk_capacity()
    });
    let (open, _) = pending.transition(freeze, arena).unwrap();
    let perp = PerpOrderV3 {
        comon_order: *open.order_base(),
        reduce_only: false,
        is_liquidation: false,
    };
    let cancel = log(PerpOrderV3Event::Cancel {
        timestamp: 200,
        lsn: 100,
    });
    sample(arena, "fsm-perp", || {
        let _result = black_box(
            black_box(&perp)
                .transition(black_box(cancel.clone()), arena)
                .unwrap(),
        );
        arena.chunk_capacity()
    });
}

#[test]
fn fixed_spot_blocks_reuse_arena_after_replay() {
    let (_, _, initial, commands) = place_fixture();
    let mut arena = Bump::with_capacity(32768);
    let cap = arena.chunk_capacity();
    let bytes = arena.allocated_bytes();
    let mut peak = 0;
    for n in 0..=10_000 {
        {
            let mut state = initial.clone();
            let block = build_block_spot_v3(&arena, &commands, &mut state).unwrap();
            assert_eq!(block.command_results.len(), 2);
            for (r, id) in block.command_results.iter().zip([1, 2]) {
                let SpotBlockCommandExecutionV3::Place {
                    result: Ok(PlaceSpotOrderPipelineV2Changes::Resting { frozen, .. }),
                    ..
                } = r
                else {
                    panic!("预期挂单")
                };
                assert_eq!(frozen.order.events()[0].lsn, 100 + id);
                assert_eq!(frozen.balance.events()[0].lsn, 100 + id);
                assert_eq!(frozen.balance.after().frozen(), Decimal::from(id * 100));
            }
            let used = cap - arena.chunk_capacity();
            if n == 0 {
                peak = used;
            }
            assert_eq!(used, peak);
            assert_eq!(arena.allocated_bytes(), bytes);
        }
        arena.reset();
        assert_eq!(arena.chunk_capacity(), cap);
    }
    println!("spot block peak {peak} bytes");
}
