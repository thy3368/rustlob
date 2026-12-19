use example_core_use_case::{BalanceV2, OrderSide, OrderTif, OrderType, PartyId};
use example_outbound_adapter::database::decode_build_block_state;
use hotstuff_demo_v3::{CommandResult, CommittedExecution};
use use_case_executor::trading::spot::v3::build_spot_block_executor_v3::{
    SpotBlockCommandExecutionV3, SpotBlockCommandV2, build_block_spot_v3,
};

use super::*;
use crate::api_server::exchange::receipt_mapper;
use crate::test_support::examples;

#[test]
fn settled_receipts_and_projections() -> crate::Result<()> {
    let genesis = crate::validators::genesis()?;
    let bytes = genesis
        .get_insert(&b"spot".to_vec())
        .ok_or("missing genesis")?;
    for (size, tif, branch) in [
        (1, OrderTif::Gtc, "filled"),
        (2, OrderTif::Gtc, "resting"),
        (2, OrderTif::Ioc, "filled"),
    ] {
        let mut state = decode_build_block_state(bytes).map_err(|e| e.to_string())?;
        let maker = PartyId::new("maker").map_err(|_| "maker")?;
        let SpotBlockCommandV2::Place(mut ask) = examples(1)?[0].command.clone() else {
            return Err("place".into());
        };
        ask.party_id = maker;
        ask.side = OrderSide::Sell;
        ask.size = 1.into();
        let account = common_entity::stable_string_entity_id("maker");
        state.user_symbol_base_balance.insert(
            (maker, ask.symbol),
            BalanceV2::new(maker, account, 0, 10, 0, 0, 0),
        );
        state.user_symbol_quote_balance.insert(
            (maker, ask.symbol),
            BalanceV2::new(maker, account, 2, 1000, 0, 0, 0),
        );
        let SpotBlockCommandV2::Place(mut bid) = examples(2)?[0].command.clone() else {
            return Err("place".into());
        };
        bid.size = size.into();
        bid.order_type = OrderType::Limit { tif };
        for (i, p) in [(1, ask), (2, bid)] {
            let entry = common_entity::LogEntrySequencer::from_metadata_with_topic(
                0,
                0,
                i,
                i,
                i,
                p.party_id,
                SpotBlockCommandV2::Place(p),
            );
            let arena = common_entity::Bump::new();
            let exec = build_block_spot_v3(&arena, &[entry], &mut state)?;
            let Some(SpotBlockCommandExecutionV3::Place { result, .. }) =
                exec.command_results.first()
            else {
                return Err("receipt".into());
            };
            let changes = result.as_ref().map_err(|_| "place failed")?;
            let status = serde_json::to_value(receipt_mapper::map_place(changes)?)?;
            if i == 2 {
                assert_eq!(status[branch]["avgPx"], "100", "{status}");
                assert_eq!(status[branch]["totalSz"], "1");
            }
        }
        super::info::assert_trade(&state)?;
    }
    Ok(())
}

#[test]
fn batch_preserves_order_and_cancel_indexes() -> crate::Result<()> {
    let transport = InProcessLeaderTransport::default();
    let nodes = cluster::start(network::StubNetwork, transport.clone())?;
    let backend = HotStuffBackend::new(transport, &nodes, &settings())?;
    tokio::runtime::Runtime::new()?.block_on(async {
        let nonce = now();
        let cloid = "0x000000000000000000000000000000ab";
        let mut batch = order();
        batch["orders"][0]["c"] = json!(cloid);
        batch["orders"][0]["t"]["limit"]["tif"] = json!("Alo");
        for (p, a) in [("100000", 10000), ("100", 0), ("100", 10000)] {
            let mut item = order()["orders"][0].clone();
            item["p"] = json!(p);
            item["a"] = json!(a);
            batch["orders"].as_array_mut().ok_or("orders")?.push(item);
        }
        let r = execute(backend.exchange.as_ref(), &batch, nonce)?;
        let statuses = &r["response"]["data"]["statuses"];
        assert_eq!(statuses[0]["resting"]["cloid"], cloid, "{r}");
        assert!(statuses[1]["error"].is_string());
        assert!(statuses[2]["error"].is_string());
        assert_eq!(statuses[3]["resting"]["oid"], nonce * 1000 + 3);
        assert_eq!(
            execute(backend.exchange.as_ref(), &batch, nonce),
            Err("Duplicate or stale nonce")
        );
        let missing_cloid = "0x000000000000000000000000000000cd";
        let oid = nonce * 1000 + 3;
        for (cancel_nonce, cancel) in [
            (
                nonce + 1,
                json!({"type":"cancelByCloid","cancels":[
                    {"asset":0,"cloid":cloid},
                    {"asset":10000,"cloid":cloid},
                    {"asset":10000,"cloid":missing_cloid}
                ]}),
            ),
            (
                nonce + 2,
                json!({"type":"cancel","cancels":[
                    {"a":0,"o":oid},
                    {"a":10000,"o":oid},
                    {"a":10000,"o":999}
                ]}),
            ),
        ] {
            let r = execute(backend.exchange.as_ref(), &cancel, cancel_nonce)?;
            let statuses = r["response"]["data"]["statuses"]
                .as_array()
                .ok_or("statuses")?;
            assert_eq!(statuses.len(), 3, "{r}");
            assert_eq!(statuses[0]["error"], "Unsupported asset", "{r}");
            assert_eq!(statuses[1], "success", "{r}");
            assert_eq!(
                statuses[2]["error"],
                json!({"LoadState":"OrderNotFound"}).to_string(),
                "{r}"
            );

            // 本地拒绝的第 0 项不提交，但后续请求 ID 仍使用原批次索引。
            for index in 1..=2 {
                let request_id = format!("{LOCAL}-{cancel_nonce}-{index}");
                let key = format!("receipt/{request_id}");
                let bytes = tokio::task::block_in_place(|| {
                    nodes.iter().find_map(|node| {
                        node.block_tree_camera()
                            .snapshot()
                            .committed_app_state(key.as_bytes())
                    })
                })
                .ok_or("missing cancel receipt")?;
                let receipt =
                    CommittedExecution::from_bytes(&request_id, bytes).map_err(|_| "receipt")?;
                let arena = common_entity::Bump::new();
                let result = receipt.result(&arena).map_err(|_| "invalid result")?;
                assert_eq!(receipt.request_id, request_id);
                assert!(matches!(result, CommandResult::Cancel(_)));
                assert_eq!(matches!(result, CommandResult::Cancel(Ok(_))), index == 1);
            }
        }

        let mut grouped = order();
        grouped["grouping"] = json!("normalTpsl");
        let mut with_builder = order();
        with_builder["builder"] = json!({"b":LOCAL,"f":1});
        for (i, unsupported) in [grouped, with_builder, json!({"type":"scheduleCancel"})]
            .iter()
            .enumerate()
        {
            assert_eq!(
                execute(backend.exchange.as_ref(), unsupported, nonce + 3 + i as u64),
                Err("Unsupported consensus action or grouping")
            );
        }
        Ok(())
    })
}
