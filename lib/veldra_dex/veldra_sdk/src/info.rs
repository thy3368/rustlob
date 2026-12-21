#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "Info SDK 边界需要构造 URL、JSON 请求和测试 HTTP 服务"
)]

use std::time::Duration;

use serde_json::value::RawValue;
use veldra_exchange_protocol::{InfoRequest, InfoResponse};

use crate::ClientConfig;

#[derive(Debug, thiserror::Error)]
pub enum InfoClientError {
    #[error("invalid client configuration: {0}")]
    Configuration(String),
    #[error("request failed: {0}")]
    Network(#[from] reqwest::Error),
    #[error("gateway returned HTTP {status}: {body}")]
    Http {
        status: reqwest::StatusCode,
        body: String,
    },
    #[error("invalid gateway response: {0}")]
    Decode(#[from] serde_json::Error),
    #[error("gateway response did not match the requested operation")]
    ResponseMismatch,
}

#[derive(Clone)]
pub struct InfoClient {
    config: ClientConfig,
    http: reqwest::Client,
}

impl InfoClient {
    pub fn builder() -> InfoClientBuilder {
        InfoClientBuilder::default()
    }

    pub async fn query(&self, request: InfoRequest) -> Result<InfoResponse, InfoClientError> {
        let kind = request.kind();
        let body = serde_json::to_vec(&request)?;
        let url = format!(
            "{}{}",
            self.config.base_url.trim_end_matches('/'),
            self.config.path
        );
        let response = self
            .http
            .post(url)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body)
            .send()
            .await?;
        let status = response.status();
        let body = response.text().await?;
        if !status.is_success() {
            return Err(InfoClientError::Http { status, body });
        }
        decode_response(kind, &body)
    }
}

pub struct InfoClientBuilder {
    config: ClientConfig,
    no_proxy: bool,
    no_redirects: bool,
}

impl Default for InfoClientBuilder {
    fn default() -> Self {
        let config = ClientConfig {
            path: "/info".to_owned(),
            ..ClientConfig::default()
        };
        Self {
            config,
            no_proxy: false,
            no_redirects: false,
        }
    }
}

impl InfoClientBuilder {
    pub fn base_url(mut self, value: impl Into<String>) -> Self {
        self.config.base_url = value.into();
        self
    }
    pub fn path(mut self, value: impl Into<String>) -> Self {
        self.config.path = value.into();
        self
    }
    pub fn timeout(mut self, value: Duration) -> Self {
        self.config.timeout = value;
        self
    }
    pub fn no_proxy(mut self) -> Self {
        self.no_proxy = true;
        self
    }
    pub fn no_redirects(mut self) -> Self {
        self.no_redirects = true;
        self
    }
    pub fn build(self) -> Result<InfoClient, InfoClientError> {
        let mut http = reqwest::Client::builder().timeout(self.config.timeout);
        if self.no_proxy {
            http = http.no_proxy();
        }
        if self.no_redirects {
            http = http.redirect(reqwest::redirect::Policy::none());
        }
        Ok(InfoClient {
            config: self.config,
            http: http.build()?,
        })
    }
}

pub(crate) fn decode_response(kind: &str, body: &str) -> Result<InfoResponse, InfoClientError> {
    match kind {
        "allMids" => Ok(InfoResponse::AllMids(
            serde_json::from_str(body).map_err(|_| InfoClientError::ResponseMismatch)?,
        )),
        "l2Book" => Ok(InfoResponse::L2Book(
            serde_json::from_str(body).map_err(|_| InfoClientError::ResponseMismatch)?,
        )),
        "recentTrades" => Ok(InfoResponse::RecentTrades(
            serde_json::from_str(body).map_err(|_| InfoClientError::ResponseMismatch)?,
        )),
        "candleSnapshot" => Ok(InfoResponse::CandleSnapshot(
            serde_json::from_str(body).map_err(|_| InfoClientError::ResponseMismatch)?,
        )),
        "orderStatus" => Ok(InfoResponse::OrderStatus(
            serde_json::from_str(body).map_err(|_| InfoClientError::ResponseMismatch)?,
        )),
        _ => {
            let raw = RawValue::from_string(body.to_owned())?;
            Ok(InfoResponse::Json(raw))
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use veldra_exchange_protocol::{Address, OrderId, OrderIdOrCloid};

    use super::*;

    async fn server(response: &'static str, expected_path: &'static str) -> String {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.expect("bind");
        let address = listener.local_addr().expect("address");
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("accept");
            let mut request = vec![0; 4096];
            let size = stream.read(&mut request).await.expect("read");
            let text =
                String::from_utf8_lossy(request.get(..size).expect("read size within buffer"));
            assert!(text.starts_with(&format!("POST {expected_path} HTTP/1.1")));
            let body = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/json\r\n\r\n{response}",
                response.len()
            );
            stream.write_all(body.as_bytes()).await.expect("write");
        });
        format!("http://{address}")
    }

    #[tokio::test]
    async fn uses_default_info_path_and_decodes_order_status() {
        let url = server(
            r#"{"status":"order","order":{"status":"open","order":{"coin":"BTC","oid":1,"orderType":"Limit","tif":"Gtc","reduceOnly":false,"children":[]}}}"#,
            "/info",
        )
        .await;
        let client = InfoClient::builder().base_url(url).build().expect("client");
        let user: Address = "0x0000000000000000000000000000000000000001"
            .parse()
            .expect("address");
        let response = client
            .query(InfoRequest::OrderStatus {
                user,
                oid: OrderIdOrCloid::Oid(OrderId(1)),
            })
            .await
            .expect("query");
        let InfoResponse::OrderStatus(value) = response else {
            panic!("unexpected response");
        };
        assert_eq!(value.status, "order");
        let order = value.order.expect("order");
        assert_eq!(order.order.oid.0, 1);
        assert_eq!(
            order.order.extra.get("orderType").map(|v| v.get()),
            Some(r#""Limit""#)
        );
        assert_eq!(order.order.reduce_only, Some(false));
    }

    #[tokio::test]
    async fn malformed_typed_response_is_rejected() {
        let url = server("[]", "/custom-info").await;
        let client = InfoClient::builder()
            .base_url(url)
            .path("/custom-info")
            .build()
            .expect("client");
        let response = client.query(InfoRequest::AllMids { dex: None }).await;
        assert!(matches!(response, Err(InfoClientError::ResponseMismatch)));
    }
}
