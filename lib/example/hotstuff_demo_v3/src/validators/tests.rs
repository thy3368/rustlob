use example_core_use_case::{CancelSpotOrderFsmV3Changes, OrderSide, OrderTif, OrderType};
use hotstuff_demo_v3::examples;
use serde_json::{Value, to_value};

use super::*;

fn field<'a>(value: &'a Value, path: &'static str) -> crate::Result<&'a Value> {
    value.pointer(path).ok_or_else(|| path.into())
}

fn initial_state() -> crate::Result<Vec<u8>> {
    genesis()?
        .get_insert(&STATE.to_vec())
        .cloned()
        .ok_or_else(|| "missing genesis".into())
}

fn place(id: u64, side: OrderSide, size: u32, tif: OrderTif) -> crate::Result<Command> {
    let [mut cmd, _] = examples(id)?;
    let SpotBlockCommandV2::Place(order) = &mut cmd.command else {
        return Err("missing place".into());
    };
    order.size = size.into();
    order.side = side;
    order.order_type = OrderType::Limit { tif };
    Ok(cmd)
}

#[test]
fn all_place_branches_preserve_stages_and_state_root() -> crate::Result<()> {
    let mut seed = decode_build_block_state(&initial_state()?).map_err(|e| e.to_string())?;
    // Demo 的命令入口固定使用 buyer，预先在父区块放入其他账户的卖单。
    for (id, name) in [(1, "maker1"), (2, "maker2")] {
        let maker = common_entity::PartyId::new(name).map_err(|_| "maker")?;
        let account = common_entity::stable_string_entity_id(name);
        let SpotBlockCommandV2::Place(mut order) =
            place(id, OrderSide::Sell, 1, OrderTif::Gtc)?.command
        else {
            return Err("maker order".into());
        };
        order.party_id = maker;
        seed.user_symbol_base_balance.insert(
            (maker, order.symbol),
            BalanceV2::new(maker, account, 0, 10, 0, 0, 0),
        );
        seed.user_symbol_quote_balance.insert(
            (maker, order.symbol),
            BalanceV2::new(maker, account, 2, 1000, 0, 0, 0),
        );
        let entry = common_entity::LogEntrySequencer::from_metadata_with_topic(
            0,
            0,
            id,
            id,
            id,
            maker,
            SpotBlockCommandV2::Place(order),
        );
        let arena = common_entity::Bump::new();
        let exec = build_block_spot_v3(&arena, &[entry], &mut seed)?;
        assert!(matches!(
            exec.command_results.first(),
            Some(SpotBlockCommandExecutionV3::Place { result: Ok(_), .. })
        ));
    }
    let parent = encode_build_block_state(&seed).map_err(|e| e.to_string())?;
    for (branch, size, tif) in [
        ("Rejected", 2, OrderTif::Alo),
        ("PartiallyFilled", 3, OrderTif::Gtc),
        ("Filled", 2, OrderTif::Gtc),
        ("CanceledAfterPartialFill", 3, OrderTif::Ioc),
    ] {
        let mut commands = [
            place(4, OrderSide::Buy, 1, OrderTif::Gtc)?,
            place(3, OrderSide::Buy, size, tif)?,
        ];
        if let Some(Command {
            command: SpotBlockCommandV2::Place(order),
            ..
        }) = commands.first_mut()
        {
            order.price = 90.into();
        }
        let (root, updates) = execute(&parent, 7, &commands)?;
        let updates = updates.ok_or("missing updates")?;
        let mut state = decode_build_block_state(&parent).map_err(|e| e.to_string())?;
        let arena = common_entity::Bump::new();
        let direct = build_block_spot_v3(&arena, &entries(7, &commands)?, &mut state)?;
        let expected: [u8; 32] =
            CryptoHasher::digest(encode_build_block_state(&state).map_err(|e| e.to_string())?)
                .into();
        assert_eq!(root, expected);
        for (cmd, outcome) in commands.iter().zip(&direct.command_results) {
            let SpotBlockCommandExecutionV3::Place { command, result } = outcome else {
                return Err("not place".into());
            };
            let bytes = updates
                .get_insert(&receipt_key(&cmd.request_id))
                .ok_or("missing receipt")?;
            let receipt: CommittedReceipt = decode(bytes)?;
            assert_eq!(receipt.request_id, cmd.request_id);
            assert_eq!(
                to_value(&receipt.result)?,
                to_value(std::collections::BTreeMap::from([("Place", result)]))?
            );
            let expected = if cmd.request_id == "place-3" {
                branch
            } else {
                "Resting"
            };
            let data = to_value(receipt.result)?;
            let changes = field(&data, "/Place/Ok")?.get(expected).ok_or(expected)?;
            assert!(
                changes.is_object(),
                "{expected} {:?}",
                field(&data, "/Place/Err")?
            );
            for stage in [
                field(changes, "/created_order/order")?,
                field(changes, "/frozen/order")?,
                field(changes, "/frozen/balance")?,
            ] {
                assert!(field(stage, "/after")?.is_object());
                assert_eq!(field(stage, "/events/0/lsn")?, command.lsn());
            }
            if expected == "Resting" {
                continue;
            }
            let matched = field(changes, "/matched")?.get(expected).ok_or(expected)?;
            assert!(field(matched, "/taker/after")?.is_object());
            if expected != "Rejected" {
                for list in [
                    field(matched, "/makers")?,
                    field(matched, "/trades")?,
                    field(changes, "/settled/settled_trades")?,
                ] {
                    assert_eq!(list.as_array().map(Vec::len), Some(2));
                }
                assert_eq!(
                    field(changes, "/settled/settled_trades/0/events")?
                        .as_array()
                        .map(Vec::len),
                    Some(2)
                );
                assert!(field(changes, "/settled/updated_balances/0/after")?.is_object());
            }
            if matches!(expected, "Rejected" | "CanceledAfterPartialFill") {
                assert!(field(changes, "/unfrozen/updated_balances/0/after")?.is_object());
            }
        }
    }
    Ok(())
}

#[test]
fn cancel_snapshots_and_event_bytes() -> crate::Result<()> {
    let mut state = decode_build_block_state(&initial_state()?).map_err(|e| e.to_string())?;
    let arena = common_entity::Bump::new();
    let execution = build_block_spot_v3(&arena, &entries(1, &examples(1)?)?, &mut state)?;
    let Some(SpotBlockCommandExecutionV3::Cancel {
        result: Ok(changes),
        ..
    }) = execution.command_results.last()
    else {
        return Err("missing cancellation".into());
    };
    let full = to_value(changes)?;
    assert!(field(&full, "/balance/after")?.is_object());
    let order_only = to_value(CancelSpotOrderFsmV3Changes::order_only(
        changes.order.clone(),
    ))?;
    assert_eq!(field(&order_only, "/balance")?, &Value::Null);
    assert_eq!(field(&order_only, "/order")?, field(&full, "/order")?);
    assert_eq!(
        field(&full, "/order/after")?,
        &to_value(changes.order.after())?
    );
    let event = changes.order.events().first().ok_or("missing event")?;
    assert_eq!(
        field(&full, "/order/events/0/encoded")?,
        &to_value(&event.encode()?[..])?
    );
    Ok(())
}

// 使用与 HTTP 客户端相同的命令，独立执行并直接序列化原始 Result。
pub(crate) fn compare_direct(
    parent: Option<State4BuildBlock>,
    commands: &[Command],
    receipts: &[&CommittedReceipt],
) -> crate::Result<State4BuildBlock> {
    let mut state = match parent {
        Some(state) => state,
        None => decode_build_block_state(&initial_state()?).map_err(|e| e.to_string())?,
    };
    let height = receipts.first().ok_or("missing receipt")?.height;
    let arena = common_entity::Bump::new();
    let direct = build_block_spot_v3(&arena, &entries(height, commands)?, &mut state)?;
    assert_eq!(direct.command_results.len(), receipts.len());
    for (outcome, receipt) in direct.command_results.iter().zip(receipts) {
        let expected = match outcome {
            SpotBlockCommandExecutionV3::Place { result, .. } => {
                to_value(std::collections::BTreeMap::from([("Place", result)]))?
            }
            SpotBlockCommandExecutionV3::Cancel { result, .. } => {
                to_value(std::collections::BTreeMap::from([("Cancel", result)]))?
            }
        };
        assert_eq!(to_value(&receipt.result)?, expected);
    }
    Ok(state)
}

#[test]
fn invalid_committed_receipts_fail_immediately() {
    for bytes in [
        None,
        Some(b"invalid".as_slice()),
        Some(br#"{"request_id":"other","height":3,"result":{"Cancel":{"Ok":{}}}}"#.as_slice()),
    ] {
        assert!(matches!(
            decode_receipt("id", bytes),
            Err(crate::SubmitError::InvalidReceipt)
        ));
    }
}

#[test]
fn structured_execution_errors() -> crate::Result<()> {
    use common_entity::{ExecutionErrorV4 as Error, UseCaseContractError};
    type Failure = Error<common_entity::EntityError, &'static str, &'static str>;
    let errors = [
        (
            Failure::Business(common_entity::EntityError::Static("rejected")),
            decode::<Value>(br#"{"Business":{"Static":"rejected"}}"#)?,
        ),
        (
            Failure::Contract(UseCaseContractError::EventPositionOutOfOrder { event_index: 3 }),
            decode::<Value>(br#"{"Contract":{"EventPositionOutOfOrder":{"event_index":3}}}"#)?,
        ),
        (
            Failure::LoadState("missing"),
            decode::<Value>(br#"{"LoadState":"missing"}"#)?,
        ),
        (
            Failure::Replay("invalid"),
            decode::<Value>(br#"{"Replay":"invalid"}"#)?,
        ),
    ];
    for (error, expected) in errors {
        assert_eq!(to_value(error)?, expected);
    }
    Ok(())
}

#[test]
fn owned_receipt_preserves_exact_values() -> crate::Result<()> {
    let cloid = common_entity::Cloid::from_bytes(u128::MAX.to_be_bytes());
    let decimal = rust_decimal::Decimal::new(1234567890123456789, 18);
    let receipt = CommittedReceipt {
        request_id: "exact".into(),
        height: 7,
        result: hotstuff_demo_v3::CommandResult::Place(Ok(Value::Object(
            [
                ("number".into(), to_value(u128::MAX)?),
                ("cloid".into(), to_value(cloid)?),
                ("price".into(), to_value(decimal)?),
            ]
            .into_iter()
            .collect(),
        ))),
    };
    let decoded: CommittedReceipt = decode(&serde_json::to_vec(&receipt)?)?;
    let result = to_value(decoded.result)?;
    let payload = field(&result, "/Place/Ok")?;
    assert_eq!(
        field(payload, "/number")?
            .as_number()
            .and_then(serde_json::Number::as_u128),
        Some(u128::MAX)
    );
    assert_eq!(field(payload, "/cloid")?, cloid.to_string().as_str());
    assert_eq!(field(payload, "/price")?, "1.234567890123456789");
    Ok(())
}
