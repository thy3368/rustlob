use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio::time::{Instant, timeout, timeout_at};
use tokio_tungstenite::tungstenite::{self, Message};
use tokio_tungstenite::{
    Connector, MaybeTlsStream, WebSocketStream, connect_async_tls_with_config,
};

use super::{ClientMessage, ServerEvent, parse_text};

pub const MAINNET_URL: &str = "wss://api.hyperliquid.xyz/ws";
pub const TESTNET_URL: &str = "wss://api.hyperliquid-testnet.xyz/ws";
const HEARTBEAT_IDLE: Duration = Duration::from_secs(30);
const HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, thiserror::Error)]
pub enum HyperliquidWsErrorV2 {
    #[error("TLS configuration failed: {0}")]
    Tls(#[from] rustls::Error),
    #[error("WebSocket connection failed: {0}")]
    Connect(#[source] Box<tungstenite::Error>),
    #[error("WebSocket frame error: {0}")]
    Frame(#[source] Box<tungstenite::Error>),
    #[error("WebSocket connection closed")]
    ConnectionClosed,
    #[error("WebSocket JSON pong timed out")]
    HeartbeatTimeout,
    #[error("failed to serialize WebSocket request: {0}")]
    Serialize(#[from] serde_json::Error),
}

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// 由调用方驱动的连接。发送失败或断线后，新的连接没有旧请求或订阅状态。
#[derive(Debug)]
pub struct HyperliquidWsClientV2 {
    stream: Socket,
    last_activity: Instant,
    pong_deadline: Option<Instant>,
    closed: bool,
    pub(super) heartbeat_idle: Duration,
    pub(super) heartbeat_timeout: Duration,
}

impl HyperliquidWsClientV2 {
    pub async fn connect_mainnet() -> Result<Self, HyperliquidWsErrorV2> {
        Self::connect(MAINNET_URL).await
    }

    pub async fn connect_testnet() -> Result<Self, HyperliquidWsErrorV2> {
        Self::connect(TESTNET_URL).await
    }

    pub async fn connect(url: &str) -> Result<Self, HyperliquidWsErrorV2> {
        // 显式选择此连接的 TLS 实现，不修改进程的默认 provider。
        let roots =
            rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let mut config = rustls::ClientConfig::builder_with_provider(
            rustls::crypto::ring::default_provider().into(),
        )
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots)
        .with_no_client_auth();
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        let connector = Connector::Rustls(config.into());
        let (stream, _) = connect_async_tls_with_config(url, None, false, Some(connector))
            .await
            .map_err(|err| HyperliquidWsErrorV2::Connect(Box::new(err)))?;
        Ok(Self {
            stream,
            last_activity: Instant::now(),
            pong_deadline: None,
            closed: false,
            heartbeat_idle: HEARTBEAT_IDLE,
            heartbeat_timeout: HEARTBEAT_TIMEOUT,
        })
    }

    pub async fn send(&mut self, message: &ClientMessage) -> Result<(), HyperliquidWsErrorV2> {
        if self.closed {
            return Err(HyperliquidWsErrorV2::ConnectionClosed);
        }
        if matches!(message, ClientMessage::Ping) {
            return self.send_ping().await;
        }
        let frame = Message::Text(serde_json::to_string(message)?);
        let result = self.stream.send(frame).await;
        self.frame_result(result)
    }

    /// 发送应用层心跳。已有 ping 在等待时共用原有截止时间。
    pub async fn send_ping(&mut self) -> Result<(), HyperliquidWsErrorV2> {
        if self.closed {
            return Err(HyperliquidWsErrorV2::ConnectionClosed);
        }
        if self.pong_deadline.is_some() {
            return Ok(());
        }
        let deadline = Instant::now()
            .checked_add(self.heartbeat_timeout)
            .unwrap_or_else(Instant::now);
        self.pong_deadline = Some(deadline);
        let send = self
            .stream
            .send(Message::Text(r#"{"method":"ping"}"#.into()));
        match timeout_at(deadline, send).await {
            Ok(result) => self.frame_result(result),
            Err(_) => Err(self.heartbeat_timeout()),
        }
    }

    /// 持续轮询以处理应用层心跳。WebSocket 控制 pong 不会应答 JSON ping。
    pub async fn recv(&mut self) -> Result<ServerEvent, HyperliquidWsErrorV2> {
        if self.closed {
            return Err(HyperliquidWsErrorV2::ConnectionClosed);
        }
        loop {
            let deadline = self.pong_deadline.unwrap_or_else(|| {
                self.last_activity
                    .checked_add(self.heartbeat_idle)
                    .unwrap_or(self.last_activity)
            });
            // 即使网络持续可读，也不允许非 pong 帧延长等待。
            if Instant::now() >= deadline {
                if self.pong_deadline.is_some() {
                    return Err(self.heartbeat_timeout());
                }
                self.send_ping().await?;
                continue;
            }
            let frame = match timeout_at(deadline, self.stream.next()).await {
                Ok(Some(result)) => self.frame_result(result)?,
                Ok(None) => return Err(self.connection_closed()),
                Err(_) => continue,
            };
            if let Some(event) = self.process_frame(frame).await? {
                return Ok(event);
            }
        }
    }

    async fn process_frame(
        &mut self,
        frame: Message,
    ) -> Result<Option<ServerEvent>, HyperliquidWsErrorV2> {
        let event = match frame {
            Message::Text(text) => parse_text(&text),
            Message::Binary(bytes) => match String::from_utf8(bytes) {
                Ok(text) => parse_text(&text),
                Err(error) => {
                    let reason = error.to_string();
                    return Ok(Some(ServerEvent::MalformedBinary {
                        bytes: error.into_bytes(),
                        reason,
                    }));
                }
            },
            // tungstenite 已排入 pong 或 close 回复，flush 立即发送。
            Message::Ping(_) => {
                let result = timeout(Duration::from_secs(1), self.stream.flush()).await;
                if let Ok(result) = result {
                    self.frame_result(result)?;
                }
                return Ok(None);
            }
            Message::Close(_) => {
                self.closed = true;
                let _ = timeout(Duration::from_secs(1), self.stream.flush()).await;
                return Err(HyperliquidWsErrorV2::ConnectionClosed);
            }
            Message::Pong(_) | Message::Frame(_) => return Ok(None),
        };
        match event {
            ServerEvent::Pong => {
                self.pong_deadline = None;
                self.last_activity = Instant::now();
            }
            ServerEvent::Malformed { .. } | ServerEvent::MalformedBinary { .. } => {}
            _ => self.last_activity = Instant::now(),
        }
        Ok(Some(event))
    }

    fn frame_result<T>(
        &mut self,
        result: Result<T, tungstenite::Error>,
    ) -> Result<T, HyperliquidWsErrorV2> {
        result.map_err(|error| match error {
            tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed => {
                self.connection_closed()
            }
            other => {
                self.closed = true;
                HyperliquidWsErrorV2::Frame(Box::new(other))
            }
        })
    }

    fn connection_closed(&mut self) -> HyperliquidWsErrorV2 {
        self.closed = true;
        HyperliquidWsErrorV2::ConnectionClosed
    }

    fn heartbeat_timeout(&mut self) -> HyperliquidWsErrorV2 {
        self.closed = true;
        HyperliquidWsErrorV2::HeartbeatTimeout
    }
}
