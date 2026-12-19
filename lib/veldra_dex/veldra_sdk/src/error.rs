#[derive(Debug, thiserror::Error)]
pub enum ExchangeClientError {
    #[error("invalid client configuration: {0}")]
    Configuration(String),
    #[error("action validation failed: {0}")]
    Validation(&'static str),
    #[error("signing failed: {0}")]
    Signing(&'static str),
    #[error("request failed: {0}")]
    Network(#[from] reqwest::Error),
    #[error("gateway returned HTTP {status}: {body}")]
    Http {
        status: reqwest::StatusCode,
        body: String,
    },
    #[error("gateway rejected action: {0}")]
    Rejected(String),
    #[error("invalid gateway response: {0}")]
    Decode(#[from] serde_json::Error),
    #[error("gateway response did not match the requested operation")]
    ResponseMismatch,
}
