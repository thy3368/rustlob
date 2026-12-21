#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::indexing_slicing,
    reason = "WebSocket SDK 边界需要组装 JSON wire 消息并解码服务端帧"
)]

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use veldra_exchange_protocol::{
    ExchangeRequest, ExchangeResponse, ExchangeResult, InfoRequest, InfoResponse, WsEvent,
    WsSubscription,
};

use crate::info::decode_response;

#[derive(Debug, thiserror::Error)]
pub enum WsClientError {
    #[error("invalid WebSocket configuration: {0}")]
    Configuration(String),
    #[error("WebSocket connection failed: {0}")]
    Connect(#[from] tokio_tungstenite::tungstenite::Error),
    #[error("WebSocket request timed out")]
    Timeout,
    #[error("WebSocket connection closed")]
    Closed,
    #[error("WebSocket protocol error: {0}")]
    Protocol(String),
    #[error("WebSocket message decode failed: {0}")]
    Decode(#[from] serde_json::Error),
    #[error("server rejected request: {0}")]
    Rejected(String),
    #[error("WebSocket event queue overflow")]
    QueueOverflow,
    #[error("WebSocket URL is invalid")]
    Url,
}

enum Command {
    Control {
        method: &'static str,
        subscription: Option<Value>,
        reply: oneshot::Sender<Result<(), WsClientError>>,
    },
    Post {
        id: u64,
        request: Value,
        reply: oneshot::Sender<Result<Value, WsClientError>>,
    },
    Close(oneshot::Sender<()>),
}
// 官方 l2Book 确认帧会回填省略的默认参数。仍须匹配币种和显式参数。
fn matches_subscription(request: &Value, ack: &Value) -> bool {
    if request == ack {
        return true;
    }
    if request["type"] != "l2Book" {
        return false;
    }
    let mut expected = request.clone();
    if let Some(fields) = expected.as_object_mut() {
        fields.entry("nSigFigs").or_insert(Value::Null);
        fields.entry("mantissa").or_insert(Value::Null);
        fields.entry("fast").or_insert(Value::Bool(false));
    }
    expected == *ack
}

struct PendingControl {
    method: &'static str,
    subscription: Option<Value>,
    reply: Option<oneshot::Sender<Result<(), WsClientError>>>,
}

async fn send_control<S>(
    sink: &mut S,
    pending: &PendingControl,
) -> Result<(), tokio_tungstenite::tungstenite::Error>
where
    S: futures_util::Sink<Message, Error = tokio_tungstenite::tungstenite::Error> + Unpin,
{
    let message = match (pending.method, pending.subscription.as_ref()) {
        ("subscribe" | "unsubscribe", Some(subscription)) => {
            json!({"method":pending.method,"subscription":subscription})
        }
        _ => json!({"method":"ping"}),
    };
    sink.send(Message::Text(message.to_string().into())).await
}

async fn send_queued_control<S>(sink: &mut S, controls: &VecDeque<PendingControl>) -> bool
where
    S: futures_util::Sink<Message, Error = tokio_tungstenite::tungstenite::Error> + Unpin,
{
    match controls.front() {
        Some(next) => send_control(sink, next).await.is_ok(),
        None => true,
    }
}

async fn finish_control<S>(
    sink: &mut S,
    controls: &mut VecDeque<PendingControl>,
    result: Result<(), WsClientError>,
) -> bool
where
    S: futures_util::Sink<Message, Error = tokio_tungstenite::tungstenite::Error> + Unpin,
{
    if let Some(pending) = controls.pop_front() {
        if let Some(reply) = pending.reply {
            let _ = reply.send(result);
        }
    }
    send_queued_control(sink, controls).await
}

#[derive(Clone)]
pub struct WsClient {
    tx: mpsc::Sender<Command>,
    events: std::sync::Arc<tokio::sync::Mutex<mpsc::Receiver<Result<WsEvent, WsClientError>>>>,
    overflowed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    timeout: Duration,
    next_id: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

impl WsClient {
    pub fn builder() -> WsClientBuilder {
        WsClientBuilder::default()
    }
    pub async fn subscribe(&self, subscription: WsSubscription) -> Result<(), WsClientError> {
        self.control("subscribe", subscription).await
    }
    pub async fn unsubscribe(&self, subscription: WsSubscription) -> Result<(), WsClientError> {
        self.control("unsubscribe", subscription).await
    }
    async fn control(
        &self,
        method: &'static str,
        subscription: WsSubscription,
    ) -> Result<(), WsClientError> {
        let value = serde_json::to_value(&subscription)?;
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Command::Control {
                method,
                subscription: Some(value),
                reply,
            })
            .await
            .map_err(|_| WsClientError::Closed)?;
        timeout(self.timeout, rx)
            .await
            .map_err(|_| WsClientError::Timeout)?
            .map_err(|_| WsClientError::Closed)?
    }
    pub async fn ping(&self) -> Result<(), WsClientError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Command::Control {
                method: "ping",
                subscription: None,
                reply,
            })
            .await
            .map_err(|_| WsClientError::Closed)?;
        timeout(self.timeout, rx)
            .await
            .map_err(|_| WsClientError::Timeout)?
            .map_err(|_| WsClientError::Closed)?
    }
    async fn post(&self, request: Value) -> Result<Value, WsClientError> {
        let id = self
            .next_id
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Command::Post { id, request, reply })
            .await
            .map_err(|_| WsClientError::Closed)?;
        timeout(self.timeout, rx)
            .await
            .map_err(|_| WsClientError::Timeout)?
            .map_err(|_| WsClientError::Closed)?
    }
    pub async fn post_info(&self, request: InfoRequest) -> Result<InfoResponse, WsClientError> {
        let kind = request.kind();
        let payload = serde_json::to_value(request)?;
        let response = self.post(json!({"type":"info","payload":payload})).await?;
        decode_response(kind, &response.to_string())
            .map_err(|e| WsClientError::Protocol(e.to_string()))
    }
    pub async fn post_action(
        &self,
        request: ExchangeRequest,
    ) -> Result<ExchangeResult, WsClientError> {
        let response = self
            .post(json!({"type":"action","payload":serde_json::to_value(request)?}))
            .await?;
        match serde_json::from_value::<ExchangeResponse>(response)? {
            ExchangeResponse::Ok(result) => Ok(result),
            ExchangeResponse::Err(error) => Err(WsClientError::Rejected(error)),
        }
    }
    pub async fn next_event(&self) -> Result<WsEvent, WsClientError> {
        match self.events.lock().await.recv().await {
            Some(event) => event,
            None if self.overflowed.load(std::sync::atomic::Ordering::Relaxed) => {
                Err(WsClientError::QueueOverflow)
            }
            None => Err(WsClientError::Closed),
        }
    }
    pub async fn close(&self) -> Result<(), WsClientError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Command::Close(reply))
            .await
            .map_err(|_| WsClientError::Closed)?;
        timeout(self.timeout, rx)
            .await
            .map_err(|_| WsClientError::Timeout)?
            .map_err(|_| WsClientError::Closed)?;
        Ok(())
    }
}

pub struct WsClientBuilder {
    base_url: String,
    path: String,
    request_timeout: Duration,
    heartbeat: Duration,
    event_capacity: usize,
}
impl Default for WsClientBuilder {
    fn default() -> Self {
        Self {
            base_url: "ws://127.0.0.1:8080".into(),
            path: "/ws".into(),
            request_timeout: Duration::from_secs(10),
            heartbeat: Duration::from_secs(30),
            event_capacity: 128,
        }
    }
}
impl WsClientBuilder {
    pub fn base_url(mut self, v: impl Into<String>) -> Self {
        self.base_url = v.into();
        self
    }
    pub fn path(mut self, v: impl Into<String>) -> Self {
        self.path = v.into();
        self
    }
    pub fn timeout(mut self, v: Duration) -> Self {
        self.request_timeout = v;
        self
    }
    pub fn heartbeat_interval(mut self, v: Duration) -> Self {
        self.heartbeat = v;
        self
    }
    pub fn event_capacity(mut self, v: usize) -> Self {
        self.event_capacity = v.max(1);
        self
    }
    pub async fn connect(self) -> Result<WsClient, WsClientError> {
        if self.heartbeat.is_zero() || self.request_timeout.is_zero() {
            return Err(WsClientError::Configuration(
                "timeouts must be positive".into(),
            ));
        }
        let url = format!("{}{}", self.base_url.trim_end_matches('/'), self.path);
        let (socket, _) = connect_async(&url).await?;
        let (tx, rx) = mpsc::channel(128);
        let (event_tx, event_rx) = mpsc::channel(self.event_capacity);
        let overflowed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        tokio::spawn(run(
            socket,
            rx,
            event_tx,
            self.heartbeat,
            std::sync::Arc::clone(&overflowed),
        ));
        Ok(WsClient {
            tx,
            events: std::sync::Arc::new(tokio::sync::Mutex::new(event_rx)),
            overflowed,
            timeout: self.request_timeout,
            next_id: Default::default(),
        })
    }
}

async fn run<S>(
    socket: S,
    mut commands: mpsc::Receiver<Command>,
    events: mpsc::Sender<Result<WsEvent, WsClientError>>,
    heartbeat: Duration,
    overflowed: std::sync::Arc<std::sync::atomic::AtomicBool>,
) where
    S: futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>>
        + futures_util::Sink<Message, Error = tokio_tungstenite::tungstenite::Error>
        + Unpin,
{
    let (mut sink, mut stream) = socket.split();
    let mut posts = BTreeMap::new();
    let mut controls: VecDeque<PendingControl> = VecDeque::new();
    let mut tick = tokio::time::interval(heartbeat);
    tick.tick().await;
    loop {
        tokio::select! {
            command=commands.recv()=>match command {
                Some(Command::Control{method,subscription,reply})=>{
                    let pending=PendingControl{method,subscription,reply:Some(reply)};
                    if controls.is_empty() && send_control(&mut sink,&pending).await.is_err(){if let Some(reply)=pending.reply{let _=reply.send(Err(WsClientError::Closed));} break}
                    controls.push_back(pending);
                },
                Some(Command::Post{id,request,reply})=>{
                    let msg=json!({"method":"post","id":id,"request":request});
                    if sink.send(Message::Text(msg.to_string().into())).await.is_err(){let _=reply.send(Err(WsClientError::Closed));break}
                    posts.insert(id,reply);
                },
                Some(Command::Close(reply))=>{let _=sink.send(Message::Close(None)).await;let _=reply.send(());break},
                None=>break
            },
            incoming=stream.next()=>match incoming {
                Some(Ok(Message::Text(text)))=> {
                    let parsed=serde_json::from_str::<Value>(&text);
                    let Ok(value)=parsed else { if events.try_send(Err(WsClientError::Protocol("invalid JSON frame".into()))).is_err(){break} continue };
                    let channel=value["channel"].as_str().unwrap_or_default();
                    if channel=="subscriptionResponse" {
                        if controls.front().is_some_and(|p| value["data"]["method"]==p.method && p.subscription.as_ref().is_none_or(|s|matches_subscription(s, &value["data"]["subscription"]))) && !finish_control(&mut sink, &mut controls, Ok(())).await {
                            break
                        }
                        continue
                    }
                    if channel=="pong" {if controls.front().is_some_and(|p|p.method=="ping") && !finish_control(&mut sink, &mut controls, Ok(())).await { break } continue}
                    if channel=="post" {
                        if let Some(id)=value.pointer("/data/id").and_then(Value::as_u64) {
                            if let Some(reply)=posts.remove(&id) {
                                let response=value["data"]["response"].clone();
                                if response["type"]=="error"{let _=reply.send(Err(WsClientError::Rejected(response["payload"].to_string())));}
                                else {let _=reply.send(Ok(response["payload"].clone()));}
                            }
                        }
                        continue
                    }
                    if channel=="error" {let err=WsClientError::Rejected(value["data"].as_str().unwrap_or("server error").to_owned()); if controls.front().is_some(){if !finish_control(&mut sink, &mut controls, Err(WsClientError::Rejected(err.to_string()))).await { break }} else if events.try_send(Err(err)).is_err(){overflowed.store(true,std::sync::atomic::Ordering::Relaxed);break} continue}
                    match decode_event(value) { Ok(event)=>if events.try_send(Ok(event)).is_err(){overflowed.store(true,std::sync::atomic::Ordering::Relaxed);break},Err(e)=>if events.try_send(Err(e)).is_err(){overflowed.store(true,std::sync::atomic::Ordering::Relaxed);break} }
                },
                Some(Ok(Message::Ping(data)))=>{if sink.send(Message::Pong(data)).await.is_err(){break}},
                Some(Ok(Message::Close(_)))|None|Some(Err(_))=>break,
                _=>{}
            },
            _=tick.tick()=>{if controls.is_empty(){let pending=PendingControl{method:"ping",subscription:None,reply:None};if send_control(&mut sink,&pending).await.is_err(){break} controls.push_back(pending);}},
        }
    }
    for (_, reply) in posts {
        let _ = reply.send(Err(WsClientError::Closed));
    }
    for pending in controls {
        if let Some(reply) = pending.reply {
            let _ = reply.send(Err(WsClientError::Closed));
        }
    }
}

fn decode_event(mut value: Value) -> Result<WsEvent, WsClientError> {
    let channel = value["channel"]
        .as_str()
        .ok_or_else(|| WsClientError::Protocol("missing channel".into()))?
        .to_owned();
    if channel == "l2" {
        if let Some(encoded) = value.pointer("/data/c").and_then(Value::as_str) {
            return Ok(WsEvent::L2CompressedIncrement(decode_compressed(encoded)?));
        }
    } else if matches!(channel.as_str(), "pac" | "sac" | "fastAssetCtxs") {
        if let Some(encoded) = value["data"].as_str() {
            value["data"] = decode_compressed(encoded)?;
        }
    }
    WsEvent::from_wire(value).map_err(Into::into)
}

fn decode_compressed(encoded: &str) -> Result<Value, WsClientError> {
    const MAX_DECOMPRESSED_BYTES: usize = 8 * 1024 * 1024;
    use base64::Engine;
    let input = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|error| WsClientError::Protocol(error.to_string()))?;
    let mut decoder = flate2::Decompress::new(false);
    let mut output = Vec::with_capacity(8192);
    let mut chunk = [0; 8192];
    let mut remaining = input.as_slice();
    loop {
        let before_in = decoder.total_in();
        let before_out = decoder.total_out();
        let status = decoder
            .decompress(remaining, &mut chunk, flate2::FlushDecompress::None)
            .map_err(|error| WsClientError::Protocol(error.to_string()))?;
        let read = decoder.total_in().saturating_sub(before_in) as usize;
        let written = decoder.total_out().saturating_sub(before_out) as usize;
        if written > MAX_DECOMPRESSED_BYTES.saturating_sub(output.len()) {
            return Err(WsClientError::Protocol(
                "compressed event exceeds limit".into(),
            ));
        }
        output.extend_from_slice(
            chunk
                .get(..written)
                .ok_or_else(|| WsClientError::Protocol("invalid compressed output".into()))?,
        );
        remaining = remaining
            .get(read..)
            .ok_or_else(|| WsClientError::Protocol("invalid compressed input".into()))?;
        if status == flate2::Status::StreamEnd {
            if !remaining.is_empty() {
                return Err(WsClientError::Protocol(
                    "compressed event has trailing bytes".into(),
                ));
            }
            return serde_json::from_slice(&output).map_err(Into::into);
        }
        if read == 0 && written == 0 {
            return Err(WsClientError::Protocol(
                "compressed event is incomplete".into(),
            ));
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::indexing_slicing
)]
mod tests {
    use futures_util::{SinkExt, StreamExt};
    use tokio::net::TcpListener;
    use tokio_tungstenite::accept_async;

    use super::*;

    #[test]
    fn l2_ack_matches_only_the_requested_book_and_defaults() {
        let request = json!({"type":"l2Book","coin":"BTC"});
        let mut ack =
            json!({"type":"l2Book","coin":"BTC","nSigFigs":null,"mantissa":null,"fast":false});
        assert!(matches_subscription(&request, &request));
        assert!(matches_subscription(&request, &ack));
        ack["fast"] = json!(true);
        assert!(!matches_subscription(&request, &ack));
        ack["fast"] = json!(false);
        ack["coin"] = json!("ETH");
        assert!(!matches_subscription(&request, &ack));
    }

    #[tokio::test]
    async fn multiplexes_subscription_events_and_concurrent_posts() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = accept_async(stream).await.unwrap();
            let subscribe = socket.next().await.unwrap().unwrap().into_text().unwrap();
            let request: Value = serde_json::from_str(&subscribe).unwrap();
            let subscription = request["subscription"].clone();
            socket.send(Message::Text(json!({"channel":"subscriptionResponse","data":{"method":"subscribe","subscription":subscription}}).to_string().into())).await.unwrap();
            socket
                .send(Message::Text(
                    json!({"channel":"trades","data":[]}).to_string().into(),
                ))
                .await
                .unwrap();
            let mut ids = Vec::new();
            for _ in 0..2 {
                let text = socket.next().await.unwrap().unwrap().into_text().unwrap();
                let value: Value = serde_json::from_str(&text).unwrap();
                ids.push(value["id"].as_u64().unwrap());
            }
            for id in ids.into_iter().rev() {
                socket.send(Message::Text(json!({"channel":"post","data":{"id":id,"response":{"type":"info","payload":{"BTC":id.to_string()}}}}).to_string().into())).await.unwrap();
            }
            let _ = socket.next().await;
        });
        let client = WsClient::builder()
            .base_url(format!("ws://{address}"))
            .heartbeat_interval(Duration::from_secs(3600))
            .connect()
            .await
            .unwrap();
        client
            .subscribe(WsSubscription::Trades { coin: "BTC".into() })
            .await
            .unwrap();
        assert_eq!(client.next_event().await.unwrap().channel(), "trades");
        let one = client.clone();
        let two = client.clone();
        let (a, b) = tokio::join!(
            one.post(json!({"type":"info","payload":{}})),
            two.post(json!({"type":"info","payload":{}}))
        );
        assert!(a.is_ok());
        assert!(b.is_ok());
        client.close().await.unwrap();
        server.await.unwrap();
    }

    #[tokio::test]
    async fn reports_bounded_event_queue_overflow() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = accept_async(stream).await.unwrap();
            let subscribe = socket.next().await.unwrap().unwrap().into_text().unwrap();
            let request: Value = serde_json::from_str(&subscribe).unwrap();
            socket
                .send(Message::Text(
                    json!({
                        "channel":"subscriptionResponse",
                        "data":{"method":"subscribe","subscription":request["subscription"]}
                    })
                    .to_string()
                    .into(),
                ))
                .await
                .unwrap();
            for _ in 0..2 {
                socket
                    .send(Message::Text(
                        json!({"channel":"trades","data":[]}).to_string().into(),
                    ))
                    .await
                    .unwrap();
            }
            let _ = socket.next().await;
        });
        let client = WsClient::builder()
            .base_url(format!("ws://{address}"))
            .heartbeat_interval(Duration::from_secs(3600))
            .event_capacity(1)
            .connect()
            .await
            .unwrap();
        client
            .subscribe(WsSubscription::Trades { coin: "BTC".into() })
            .await
            .unwrap();
        assert_eq!(client.next_event().await.unwrap().channel(), "trades");
        assert!(matches!(
            client.next_event().await,
            Err(WsClientError::QueueOverflow)
        ));
        server.await.unwrap();
    }
}
