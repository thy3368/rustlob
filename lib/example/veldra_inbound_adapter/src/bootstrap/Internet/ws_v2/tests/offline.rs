use std::io::Write;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use flate2::Compression;
use flate2::write::DeflateEncoder;
use futures_util::{SinkExt, StreamExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{WebSocketStream, accept_async};

use super::*;

fn encode(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

fn data_event(channel: &str, data: Value) -> ServerEvent {
    parse_text(&json!({"channel":channel,"data":data}).to_string())
}

#[test]
fn subscription_ack_and_raw_subscription_preserve_fields() {
    let subscription = SubscriptionRequest::Raw(
        RawValue::from_string(r#"{"type":"webData2","user":"0x00","future":null}"#.into()).unwrap(),
    );
    assert_eq!(
        serde_json::to_value(ClientMessage::subscribe(subscription))
            .unwrap()
            .pointer("/subscription/future"),
        Some(&Value::Null)
    );
    for (wire, method) in [
        ("subscribe", SubscriptionMethod::Subscribe),
        ("unsubscribe", SubscriptionMethod::Unsubscribe),
    ] {
        let ServerEvent::SubscriptionResponse(ack) = data_event(
            "subscriptionResponse",
            json!({
                "method":wire,"subscription":{"type":"l2Book","coin":"BTC","nSigFigs":null,"mantissa":null,"added":9},"extra":true
            }),
        ) else {
            panic!("expected acknowledgement");
        };
        assert_eq!(ack.method, method);
        assert_eq!(ack.subscription.kind, "l2Book");
        assert_eq!(ack.subscription.fields.get("nSigFigs"), Some(&Value::Null));
        assert_eq!(ack.subscription.fields.get("added"), Some(&json!(9)));
        assert_eq!(ack.extra.get("extra"), Some(&json!(true)));
    }
}

#[test]
fn l2_snapshot_and_both_diff_encodings() {
    let snapshot = data_event(
        "l2",
        json!({"s":{"coin":"BTC","time":4,"levels":[[{"px":"2.000","sz":"3.0","n":2}],[]]}}),
    );
    let ServerEvent::Data(snapshot) = snapshot else {
        panic!("expected snapshot");
    };
    let ChannelData::L2(L2::Snapshot(book)) = *snapshot else {
        panic!("expected l2 snapshot");
    };
    let [bids, asks] = book.levels;
    assert_eq!(bids.first().unwrap().px, "2.000");
    assert!(asks.is_empty());

    let diff = json!({"c":"BTC","t":5,"l":[[{"p":"2.000","s":"1.01"}],[]],"r":[[1,3],[]]});
    let plain = data_event("l2", json!({"u":diff}));
    let compressed = data_event(
        "l2",
        json!({"c":STANDARD.encode(encode(diff.to_string().as_bytes()))}),
    );
    assert_eq!(plain, compressed);
    let ServerEvent::Data(event) = plain else {
        panic!("expected l2 data");
    };
    let ChannelData::L2(L2::Increment(delta)) = *event else {
        panic!("expected l2 diff");
    };
    assert_eq!(delta.removed, [vec![1, 3], vec![]]);
    let [bids, _] = delta.levels;
    assert_eq!(bids.first().unwrap().sz, "1.01");
}

#[test]
fn compressed_asset_updates_preserve_null_and_positions() {
    // 官方 fastAssetCtxs 样例。
    let example = json!(
        "q1ZyCnFWsqpWyk0syg6oULJSsjQ3NTDQM1Wq1VFyDfFAkTI2MzXQMwJLVVRWWfmFuTiiyBuamOoZKdXWAgA="
    );
    let ServerEvent::Data(event) = data_event("fastAssetCtxs", example) else {
        panic!("expected fastAssetCtxs");
    };
    let ChannelData::FastAssetCtxs(updates) = *event else {
        panic!("expected typed contexts");
    };
    assert_eq!(
        updates.get("BTC").unwrap().mark_px,
        FieldUpdate::Value("97500.5".into())
    );
    assert_eq!(updates.get("BTC").unwrap().mid_px, FieldUpdate::Missing);

    let compressed = |bytes| json!(STANDARD.encode(encode(bytes)));
    let ServerEvent::Data(event) = data_event(
        "pac",
        compressed(br#"[["",[{},{"midPx":null}]],["xyz",[{"midPx":"1.00"}]],["abc",[]]]"#),
    ) else {
        panic!("expected pac");
    };
    let ChannelData::Pac(updates) = *event else {
        panic!("expected perp contexts");
    };
    assert_eq!(
        updates
            .iter()
            .map(|(dex, _)| dex.as_str())
            .collect::<Vec<_>>(),
        ["", "xyz", "abc"]
    );
    let positions = &updates.first().unwrap().1;
    assert_eq!(positions.first().unwrap().mid_px, FieldUpdate::Missing);
    assert_eq!(positions.get(1).unwrap().mid_px, FieldUpdate::Null);
    assert_eq!(
        updates.get(1).unwrap().1.first().unwrap().mid_px,
        FieldUpdate::Value("1.00".into())
    );

    let ServerEvent::Data(event) = data_event(
        "sac",
        compressed(br#"{"@1":{"midPx":null,"circulatingSupply":"2.50","future":null}}"#),
    ) else {
        panic!("expected sac");
    };
    let ChannelData::Sac(updates) = *event else {
        panic!("expected spot contexts");
    };
    let coin = updates.get("@1").unwrap();
    assert_eq!(coin.mid_px, FieldUpdate::Null);
    assert_eq!(coin.mark_px, FieldUpdate::Missing);
    assert_eq!(coin.circulating_supply, FieldUpdate::Value("2.50".into()));
    assert_eq!(coin.extra.get("future"), Some(&Value::Null));
}

#[test]
fn bad_deflate_and_oversize_frames_are_malformed() {
    use super::super::compression::{DecodeError, MAX_DECOMPRESSED_BYTES, inflate};
    let compressed = encode(b"123456789");
    assert_eq!(inflate(&compressed, 9).unwrap(), b"123456789");
    assert!(matches!(
        inflate(&compressed, 8),
        Err(DecodeError::OutputLimit(8))
    ));
    let mut truncated = compressed.clone();
    truncated.pop().unwrap();
    let mut trailing = compressed;
    trailing.push(3);
    for invalid in [
        json!("@"),
        json!(STANDARD.encode(truncated)),
        json!(STANDARD.encode(trailing)),
        json!(STANDARD.encode(encode(&vec![
            b' ';
            MAX_DECOMPRESSED_BYTES.saturating_add(1)
        ]))),
    ] {
        assert!(
            matches!(data_event("fastAssetCtxs", invalid), ServerEvent::Malformed { channel: Some(channel), .. } if channel == "fastAssetCtxs")
        );
    }
}

#[test]
fn candles_orders_and_wrapped_account_data_decode() {
    let candle =
        json!({"t":1,"T":2,"s":"BTC","i":"1m","o":"1","h":"2","l":"0.5","c":"1","v":"4","n":3});
    let single = data_event("candle", candle.clone());
    assert_eq!(single, data_event("candle", json!([candle])));
    assert!(matches!(single, ServerEvent::Data(data) if matches!(*data, ChannelData::Candle(_))));
    let order = json!({"coin":"BTC","side":"B","limitPx":"123.00","sz":"2","oid":7,"timestamp":100,"origSz":"3","cloid":null});
    let ServerEvent::Data(data) = data_event(
        "orderUpdates",
        json!([{"order": order,"status":"open","statusTimestamp":200}]),
    ) else {
        panic!("expected order update");
    };
    let ChannelData::OrderUpdates(updates) = *data else {
        panic!("expected typed order");
    };
    let update = updates.first().unwrap();
    assert_eq!(update.order.limit_px, "123.00");
    assert_eq!(update.status, "open");
    assert_eq!(update.status_timestamp, 200);
    let empty_margin =
        json!({"accountValue":"0","totalNtlPos":"0","totalRawUsd":"0","totalMarginUsed":"0"});
    let clearing = json!({"assetPositions":[],"marginSummary":empty_margin,"crossMarginSummary":empty_margin,"crossMaintenanceMarginUsed":"0","withdrawable":"0"});
    for (channel, payload) in [
        ("notification", json!({"notification":"fixture"})),
        ("user", json!({"fills":[]})),
        (
            "clearinghouseState",
            json!({"dex":"","user":"0x00","clearinghouseState":clearing}),
        ),
        (
            "openOrders",
            json!({"dex":"","user":"0x00","orders":[order]}),
        ),
        (
            "allDexsClearinghouseState",
            json!({"user":"0x00","clearinghouseStates":[["",clearing]]}),
        ),
        ("allDexsAssetCtxs", json!({"ctxs":[["",[]]]})),
        (
            "spotState",
            json!({"user":"0x00","spotState":{"balances":[{"coin":"USDC","token":0,"hold":"0","total":"1.00","entryNtl":"0"}]}}),
        ),
        ("twapStates", json!({"dex":"","user":"0x00","states":[]})),
        (
            "userTwapSliceFills",
            json!({"user":"0x00","isSnapshot":true,"twapSliceFills":[]}),
        ),
        ("outcomeMetaUpdates", json!([{"outcomeSettled":4}])),
        ("allMids", json!({"mids":{"BTC":"123.00"}})),
    ] {
        let ServerEvent::Data(data) = data_event(channel, payload) else {
            panic!("{channel}");
        };
        assert_eq!(evidence(&data).0, channel);
    }
}

#[test]
fn unknown_and_malformed_frames_keep_original_text() {
    let unknown = r#"{ "channel": "future", "data": { "foo": null } }"#;
    assert_eq!(
        parse_text(unknown),
        ServerEvent::Unknown {
            channel: "future".into(),
            raw: unknown.into()
        }
    );
    let malformed = r#"{ "channel": "trades", "data": { "foo": null } }"#;
    assert!(
        matches!(parse_text(malformed), ServerEvent::Malformed { channel: Some(channel), raw, .. } if channel == "trades" && raw == malformed)
    );
    assert!(
        matches!(parse_text("not JSON"), ServerEvent::Malformed { channel: None, raw, .. } if raw == "not JSON")
    );
}

#[test]
fn post_responses_and_outgoing_raw_payload() {
    for (kind, payload, post_payload) in [
        (
            "info",
            json!({"type":"l2Book","data":null}),
            PostPayload::Info(json!({"type":"l2Book","data":null})),
        ),
        (
            "action",
            json!({"status":"ok"}),
            PostPayload::Action(json!({"status":"ok"})),
        ),
        (
            "error",
            json!("400 Bad Request"),
            PostPayload::Error(ProtocolError::Message("400 Bad Request".into())),
        ),
    ] {
        assert_eq!(
            data_event(
                "post",
                json!({"id":8,"headers":{"rate-limit-remaining":"0.5"},"response":{"type":kind,"payload":payload}})
            ),
            ServerEvent::Post(PostResponse {
                id: 8,
                response: post_payload,
                headers: Some(json!({"rate-limit-remaining":"0.5"}))
            })
        );
    }
    assert_eq!(
        data_event("error", json!("invalid request")),
        ServerEvent::Error(ProtocolError::Message("invalid request".into()))
    );
    let raw = inert_signed_payload();
    let text = serde_json::to_string(&ClientMessage::Post {
        id: 34,
        request: PostRequest::Action(raw.clone()),
    })
    .unwrap();
    assert_eq!(
        text,
        format!(
            r#"{{"method":"post","id":34,"request":{{"type":"action","payload":{}}}}}"#,
            raw.get()
        )
    );
}

async fn listen() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    (listener, url)
}
async fn accept(listener: &TcpListener) -> WebSocketStream<TcpStream> {
    let (stream, _) = listener.accept().await.unwrap();
    accept_async(stream).await.unwrap()
}
async fn next_frame(ws: &mut WebSocketStream<TcpStream>) -> Message {
    ws.next().await.unwrap().unwrap()
}

#[tokio::test]
async fn reconnect_resubscribes_explicitly_and_does_not_resend_action() {
    let (listener, url) = listen().await;
    let server = tokio::spawn(async move {
        let mut ws = accept(&listener).await;
        let raw = next_frame(&mut ws).await.into_text().unwrap();
        assert!(raw.contains(inert_signed_payload().get()));
        ws.send(Message::Ping(vec![4, 2])).await.unwrap();
        assert_eq!(next_frame(&mut ws).await, Message::Pong(vec![4, 2]));
        ws.send(Message::Close(None)).await.unwrap();
        assert_eq!(next_frame(&mut ws).await, Message::Close(None));

        let mut ws = accept(&listener).await;
        let raw = next_frame(&mut ws).await.into_text().unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&raw).unwrap(),
            json!({"method":"subscribe","subscription":{"type":"l2","c":"BTC"}})
        );
        ws.send(Message::Text(
            r#"{"channel":"l2","data":{"s":{"coin":"BTC","time":17,"levels":[[],[]]}}}"#.into(),
        ))
        .await
        .unwrap();
        assert!(
            timeout(Duration::from_millis(100), ws.next())
                .await
                .is_err()
        );
    });
    let mut client = HyperliquidWsClientV2::connect(&url).await.unwrap();
    client
        .send(&ClientMessage::Post {
            id: 1,
            request: PostRequest::Action(inert_signed_payload()),
        })
        .await
        .unwrap();
    assert!(matches!(
        timeout(Duration::from_secs(2), client.recv())
            .await
            .unwrap(),
        Err(HyperliquidWsErrorV2::ConnectionClosed)
    ));
    let mut client = HyperliquidWsClientV2::connect(&url).await.unwrap();
    client
        .send(&ClientMessage::subscribe(Subscription::L2 {
            c: "BTC".into(),
            s: None,
            m: None,
        }))
        .await
        .unwrap();
    let ServerEvent::Data(data) = client.recv().await.unwrap() else {
        panic!("expected snapshot after reconnect");
    };
    assert!(matches!(
        *data,
        ChannelData::L2(L2::Snapshot(Book { time: 17, .. }))
    ));
    server.await.unwrap();
}

#[tokio::test]
async fn heartbeat_uses_application_idle_and_requires_json_pong() {
    let (listener, url) = listen().await;
    let mut connect = Box::pin(HyperliquidWsClientV2::connect(&url));
    let (client, mut ws) = tokio::join!(&mut connect, accept(&listener));
    let mut client = client.unwrap();
    client.heartbeat_idle = Duration::from_millis(30);
    client.heartbeat_timeout = Duration::from_millis(100);
    let server = tokio::spawn(async move {
        assert_eq!(
            next_frame(&mut ws).await,
            Message::Text(r#"{"method":"ping"}"#.into())
        );
        ws.send(Message::Text(r#"{"channel":"pong"}"#.into()))
            .await
            .unwrap();
        assert_eq!(
            next_frame(&mut ws).await,
            Message::Text(r#"{"method":"ping"}"#.into())
        );
        ws.send(Message::Pong(vec![2])).await.unwrap();
        ws // 保持连接，确保客户端因心跳超时退出。
    });
    assert_eq!(
        timeout(Duration::from_secs(2), client.recv())
            .await
            .unwrap()
            .unwrap(),
        ServerEvent::Pong
    );

    client.heartbeat_timeout = Duration::from_millis(40);
    client.send_ping().await.unwrap();
    assert!(matches!(
        client.recv().await,
        Err(HyperliquidWsErrorV2::HeartbeatTimeout)
    ));
    assert!(matches!(
        client.recv().await,
        Err(HyperliquidWsErrorV2::ConnectionClosed)
    ));
    server.await.unwrap();
}

#[tokio::test]
async fn malformed_application_frame_does_not_reset_heartbeat_deadline() {
    let (listener, url) = listen().await;
    let mut connect = Box::pin(HyperliquidWsClientV2::connect(&url));
    let (client, mut ws) = tokio::join!(&mut connect, accept(&listener));
    let mut client = client.unwrap();
    client.heartbeat_timeout = Duration::from_millis(40);
    client.send_ping().await.unwrap();
    let _ = next_frame(&mut ws).await;
    ws.send(Message::Text("not JSON".into())).await.unwrap();
    assert!(matches!(
        client.recv().await.unwrap(),
        ServerEvent::Malformed { .. }
    ));
    ws.send(Message::Pong(vec![2])).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(matches!(
        client.recv().await,
        Err(HyperliquidWsErrorV2::HeartbeatTimeout)
    ));
    assert!(matches!(
        client.recv().await,
        Err(HyperliquidWsErrorV2::ConnectionClosed)
    ));
}

#[test]
fn all_subscriptions_send_protocol_fields() {
    for (subscription, expected) in subscriptions("0x1111111111111111111111111111111111111111") {
        assert_eq!(
            serde_json::to_value(ClientMessage::subscribe(subscription.clone())).unwrap(),
            json!({"method":"subscribe","subscription":expected})
        );
        assert_eq!(
            serde_json::to_value(ClientMessage::unsubscribe(subscription)).unwrap(),
            json!({"method":"unsubscribe","subscription":expected})
        );
    }
    assert_eq!(
        serde_json::to_value(Subscription::L2 {
            c: "BTC".into(),
            s: None,
            m: None
        })
        .unwrap(),
        json!({"type":"l2","c":"BTC"})
    );
}
