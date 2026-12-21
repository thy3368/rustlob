#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "离线协议层使用 JSON 编解码、Tokio 宏与同步内存状态，未进入撮合热路径"
)]
use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::time::{Duration, Instant, interval, timeout};

use super::error::error;
use super::post::post;
use super::subscription::Connection;
fn handle(c: &mut Connection, input: &str) -> Result<Vec<Value>, &'static str> {
    let v: Value = serde_json::from_str(input).map_err(|_| "Invalid JSON")?;
    match v["method"].as_str() {
        Some("ping") => Ok(vec![json!({"channel":"pong"})]),
        Some("post") => Ok(vec![post(&c.ws, &v)?]),
        Some("subscribe" | "unsubscribe") => {
            let first = c.change(&v["subscription"], v["method"] == "subscribe")?;
            let mut subscription = v["subscription"].clone();
            if subscription["type"] == "l2Book" {
                if let Some(fields) = subscription.as_object_mut() {
                    fields.entry("nSigFigs").or_insert(Value::Null);
                    fields.entry("mantissa").or_insert(Value::Null);
                    fields.entry("fast").or_insert(Value::Bool(false));
                }
            }
            let mut frames = vec![
                json!({"channel":"subscriptionResponse","data":{"method":v["method"],"subscription":subscription}}),
            ];
            frames.extend(first);
            Ok(frames)
        }
        _ => Err("Invalid method"),
    }
}
fn message(v: Value) -> Message {
    Message::Text(v.to_string().into())
}
pub async fn run(socket: WebSocket, mut c: Connection) {
    let (mut sink, mut source) = socket.split();
    let (tx, mut rx) = mpsc::channel::<Message>(128);
    let writer = async move {
        while let Some(m) = rx.recv().await {
            if !matches!(
                timeout(Duration::from_secs(5), sink.send(m)).await,
                Ok(Ok(()))
            ) {
                break;
            }
        }
    };
    let reader = async move {
        let mut tick = interval(Duration::from_secs(1));
        tick.tick().await;
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut last = Instant::now();
        loop {
            tokio::select! {
                incoming = source.next() => {
                    let Some(Ok(m)) = incoming else {break};
                    last = Instant::now();
                    if !c.permitted(){break}
                    let frames = match m {
                        Message::Close(_) => break,
                        Message::Text(t) => handle(&mut c,&t).unwrap_or_else(|e|vec![error(e)]),
                        Message::Binary(_) => vec![error("Expected text")],
                        Message::Ping(_) | Message::Pong(_) => continue,
                    };
                    for v in frames {
                        if tx.try_send(message(v)).is_err(){return}
                    }
                }
                _ = tick.tick() => {
                    if last.elapsed().as_secs()>=60 {break}
                    for stream in &mut c.active {
                        let Some(event) = stream.next(&c.ws).unwrap_or_else(|e|Some(error(e))) else {continue};
                        if !matches!(timeout(Duration::from_millis(250),tx.send(message(event))).await,Ok(Ok(()))) {
                            return
                        }
                    }
                }
            }
        }
        let _ = tx.try_send(Message::Close(None));
    };
    tokio::pin!(writer);
    tokio::select! {
        _ = &mut writer => {},
        _ = reader => { let _ = timeout(Duration::from_secs(1),writer).await; }
    }
}
