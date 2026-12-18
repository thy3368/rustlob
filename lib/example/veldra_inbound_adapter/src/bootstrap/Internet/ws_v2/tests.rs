#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout
)]

use std::collections::BTreeSet;
use std::time::Duration;

use serde_json::value::RawValue;
use serde_json::{Value, json};

use super::*;

mod offline;

fn subscriptions(user: &str) -> [(Subscription, Value); 27] {
    [
        (
            Subscription::Notification { user: user.into() },
            json!({ "type": "notification", "user": user }),
        ),
        (
            Subscription::WebData3 { user: user.into() },
            json!({ "type": "webData3", "user": user }),
        ),
        (
            Subscription::TwapStates {
                user: user.into(),
                dex: "".into(),
            },
            json!({ "type": "twapStates", "user": user, "dex": "" }),
        ),
        (
            Subscription::ClearinghouseState {
                user: user.into(),
                dex: "".into(),
            },
            json!({ "type": "clearinghouseState", "user": user, "dex": "" }),
        ),
        (
            Subscription::OpenOrders {
                user: user.into(),
                dex: "".into(),
            },
            json!({ "type": "openOrders", "user": user, "dex": "" }),
        ),
        (
            Subscription::Candle {
                coin: "BTC".into(),
                interval: "1m".into(),
            },
            json!({ "type": "candle", "coin": "BTC", "interval": "1m" }),
        ),
        (
            Subscription::L2Book {
                coin: "BTC".into(),
                n_sig_figs: Some(5),
                mantissa: Some(2),
            },
            json!({ "type": "l2Book", "coin": "BTC", "nSigFigs": 5, "mantissa": 2 }),
        ),
        (
            Subscription::Trades { coin: "BTC".into() },
            json!({ "type": "trades", "coin": "BTC" }),
        ),
        (
            Subscription::OrderUpdates { user: user.into() },
            json!({ "type": "orderUpdates", "user": user }),
        ),
        (
            Subscription::UserEvents { user: user.into() },
            json!({ "type": "userEvents", "user": user }),
        ),
        (
            Subscription::UserFills {
                user: user.into(),
                aggregate_by_time: Some(false),
            },
            json!({ "type": "userFills", "user": user, "aggregateByTime": false }),
        ),
        (
            Subscription::UserFundings { user: user.into() },
            json!({ "type": "userFundings", "user": user }),
        ),
        (
            Subscription::UserNonFundingLedgerUpdates { user: user.into() },
            json!({ "type": "userNonFundingLedgerUpdates", "user": user }),
        ),
        (
            Subscription::ActiveAssetCtx { coin: "BTC".into() },
            json!({ "type": "activeAssetCtx", "coin": "BTC" }),
        ),
        (
            Subscription::ActiveAssetData {
                user: user.into(),
                coin: "BTC".into(),
            },
            json!({ "type": "activeAssetData", "user": user, "coin": "BTC" }),
        ),
        (
            Subscription::UserTwapSliceFills { user: user.into() },
            json!({ "type": "userTwapSliceFills", "user": user }),
        ),
        (
            Subscription::UserTwapHistory { user: user.into() },
            json!({ "type": "userTwapHistory", "user": user }),
        ),
        (
            Subscription::Bbo { coin: "BTC".into() },
            json!({ "type": "bbo", "coin": "BTC" }),
        ),
        (
            Subscription::SpotState {
                user: user.into(),
                is_portfolio_margin: Some(false),
            },
            json!({ "type": "spotState", "user": user, "isPortfolioMargin": false }),
        ),
        (
            Subscription::AllDexsClearinghouseState { user: user.into() },
            json!({ "type": "allDexsClearinghouseState", "user": user }),
        ),
        (
            Subscription::OutcomeMetaUpdates,
            json!({ "type": "outcomeMetaUpdates" }),
        ),
        (
            Subscription::FastAssetCtxs,
            json!({ "type": "fastAssetCtxs" }),
        ),
        (
            Subscription::L2 {
                c: "BTC".into(),
                s: Some(5),
                m: Some(2),
            },
            json!({ "type": "l2", "c": "BTC", "s": 5, "m": 2 }),
        ),
        (Subscription::Pac, json!({ "type": "pac" })),
        (Subscription::Sac, json!({ "type": "sac" })),
        (
            Subscription::AllMids {
                dex: Some("".into()),
            },
            json!({ "type": "allMids", "dex": "" }),
        ),
        (
            Subscription::AllDexsAssetCtxs,
            json!({ "type": "allDexsAssetCtxs" }),
        ),
    ]
}

fn inert_signed_payload() -> Box<RawValue> {
    RawValue::from_string(r#"{ "nonce":1713825891591, "action":{"type":"futureAction","z":null,"a":1}, "signature":{"r":"fixture","s":"fixture","v":27}, "vaultAddress":null }"#.into()).unwrap()
}

#[tokio::test]
#[ignore = "显式启用的主网只读验收"]
async fn mainnet_read_only() {
    assert_eq!(
        std::env::var("HYPERLIQUID_WS_V2_MAINNET").as_deref(),
        Ok("1")
    );
    let user = std::env::var("HYPERLIQUID_WS_V2_USER").ok();
    if let Some(user) = &user {
        assert!(
            user.starts_with("0x")
                && user.len() == 42
                && user.bytes().skip(2).all(|b| b.is_ascii_hexdigit())
        );
    }
    let mut client = tokio::time::timeout(
        Duration::from_secs(10),
        HyperliquidWsClientV2::connect_mainnet(),
    )
    .await
    .expect("mainnet connect deadline")
    .expect("mainnet connect");
    let mut sent = Vec::new();
    for (subscription, json) in subscriptions(user.as_deref().unwrap_or_default()) {
        if json.get("user").is_none() || user.is_some() {
            let subscription = match subscription {
                Subscription::L2 { c, .. } => Subscription::L2 {
                    c,
                    s: None,
                    m: None,
                },
                Subscription::L2Book { coin, .. } => Subscription::L2Book {
                    coin,
                    n_sig_figs: None,
                    mantissa: None,
                },
                Subscription::SpotState { user, .. } => Subscription::SpotState {
                    user,
                    is_portfolio_margin: None,
                },
                other => other,
            };
            client
                .send(&ClientMessage::subscribe(subscription.clone()))
                .await
                .unwrap();
            sent.push((json["type"].as_str().unwrap().to_owned(), subscription));
        }
    }
    let info = RawValue::from_string(r#"{"type":"l2Book","coin":"BTC"}"#.into()).unwrap();
    client
        .send(&ClientMessage::Post {
            id: 17,
            request: PostRequest::Info(info),
        })
        .await
        .unwrap();
    client.send_ping().await.unwrap();

    let (mut acks, mut data, mut unsubscribed) =
        (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    let (mut info_ok, mut pong) = (false, false);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while let Ok(event) = tokio::time::timeout_at(deadline, client.recv()).await {
        match event.unwrap() {
            ServerEvent::SubscriptionResponse(ack) => {
                if acks.insert(ack.subscription.kind.clone()) {
                    println!("ack {}", ack.subscription.kind);
                }
            }
            ServerEvent::Data(value) => {
                let (kind, sample) = evidence(&value);
                if data.insert(kind) {
                    println!("data {kind} {sample}");
                }
            }
            ServerEvent::Post(post) if post.id == 17 => {
                let PostPayload::Info(payload) = post.response else {
                    panic!("post/info rejected: {post:?}")
                };
                assert_eq!(
                    payload.pointer("/data/coin").and_then(Value::as_str),
                    Some("BTC")
                );
                info_ok = true;
                println!(
                    "post/info id=17 BTC time={}",
                    payload.pointer("/data/time").unwrap_or(&Value::Null)
                );
            }
            ServerEvent::Pong => {
                pong = true;
                println!("pong");
            }
            ServerEvent::Malformed {
                channel,
                raw,
                reason,
            } => {
                println!(
                    "malformed {channel:?} {reason} {}",
                    raw.chars().take(350).collect::<String>()
                );
            }
            ServerEvent::Error(error) => println!("protocol error {error:?}"),
            _ => {}
        }
    }
    for (name, sub) in &sent {
        if acks.contains(name) {
            client
                .send(&ClientMessage::unsubscribe(sub.clone()))
                .await
                .unwrap();
        }
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while unsubscribed.len() < acks.len() {
        match tokio::time::timeout_at(deadline, client.recv()).await {
            Ok(Ok(ServerEvent::SubscriptionResponse(ack)))
                if ack.method == SubscriptionMethod::Unsubscribe =>
            {
                unsubscribed.insert(ack.subscription.kind);
            }
            Ok(Ok(_)) => {}
            _ => break,
        }
    }
    for (name, _) in &sent {
        let event_name = if name == "userEvents" {
            "user"
        } else {
            name.as_str()
        };
        println!(
            "coverage {name} ack={} data={} unsubscribe={}",
            acks.contains(name),
            data.contains(event_name) || (name == "l2" && data.contains("l2 snapshot")),
            unsubscribed.contains(name)
        );
    }
    println!(
        "{} subscription confirmations, {} unsubscribe confirmations",
        acks.len(),
        unsubscribed.len()
    );
    assert!(info_ok && pong);
    for required in [
        "l2 snapshot",
        "l2 increment",
        "fastAssetCtxs",
        "pac",
        "sac",
        "candle",
    ] {
        assert!(
            data.contains(required),
            "missing mainnet data for {required}"
        );
    }
    assert_eq!(acks.len(), sent.len());
    assert_eq!(unsubscribed, acks);
}

fn evidence(data: &ChannelData) -> (&'static str, String) {
    let (channel, length) = match data {
        ChannelData::L2(L2::Snapshot(book)) => {
            return ("l2 snapshot", format!("{} time={}", book.coin, book.time));
        }
        ChannelData::L2(L2::Increment(diff)) => {
            return ("l2 increment", format!("{} time={}", diff.coin, diff.time));
        }
        ChannelData::L2Book(book) => {
            return ("l2Book", format!("{} time={}", book.coin, book.time));
        }
        ChannelData::Bbo(bbo) => return ("bbo", format!("{} time={}", bbo.coin, bbo.time)),
        ChannelData::ActiveAssetCtx(ctx) => return ("activeAssetCtx", ctx.coin.clone()),
        ChannelData::ActiveAssetData(ctx) => return ("activeAssetData", ctx.coin.clone()),
        ChannelData::Trades(trades) => {
            return (
                "trades",
                format!(
                    "count={} time={:?}",
                    trades.len(),
                    trades.first().map(|t| t.time)
                ),
            );
        }
        ChannelData::Pac(dexs) => {
            return (
                "pac",
                format!(
                    "dexs={} first={:?}",
                    dexs.len(),
                    dexs.first().map(|(dex, assets)| (dex, assets.len()))
                ),
            );
        }
        ChannelData::Candle(candles) => {
            return (
                "candle",
                format!(
                    "count={} open_time={:?}",
                    candles.len(),
                    candles.first().map(|c| c.open_time)
                ),
            );
        }
        ChannelData::FastAssetCtxs(coins) => ("fastAssetCtxs", coins.len()),
        ChannelData::Sac(coins) => ("sac", coins.len()),
        ChannelData::AllMids(mids) => ("allMids", mids.mids.len()),
        ChannelData::AllDexsAssetCtxs(ctx) => ("allDexsAssetCtxs", ctx.ctxs.len()),
        ChannelData::OrderUpdates(orders) => ("orderUpdates", orders.len()),
        ChannelData::UserFills(event) => ("userFills", event.fills.len()),
        ChannelData::UserFundings(event) => ("userFundings", event.fundings.len()),
        ChannelData::UserNonFundingLedgerUpdates(event) => (
            "userNonFundingLedgerUpdates",
            event.non_funding_ledger_updates.len(),
        ),
        ChannelData::UserTwapHistory(event) => ("userTwapHistory", event.history.len()),
        ChannelData::UserTwapSliceFills(event) => {
            ("userTwapSliceFills", event.twap_slice_fills.len())
        }
        ChannelData::TwapStates(event) => ("twapStates", event.states.len()),
        ChannelData::WebData3(event) => ("webData3", event.perp_dex_states.len()),
        ChannelData::ClearinghouseState(event) => (
            "clearinghouseState",
            event.clearinghouse_state.asset_positions.len(),
        ),
        ChannelData::OpenOrders(event) => ("openOrders", event.orders.len()),
        ChannelData::SpotState(event) => ("spotState", event.spot_state.balances.len()),
        ChannelData::AllDexsClearinghouseState(event) => (
            "allDexsClearinghouseState",
            event.clearinghouse_states.len(),
        ),
        ChannelData::OutcomeMetaUpdates(event) => ("outcomeMetaUpdates", event.len()),
        ChannelData::Notification(_) => ("notification", 1),
        ChannelData::User(_) => ("user", 1),
    };
    (channel, format!("count={length}"))
}
