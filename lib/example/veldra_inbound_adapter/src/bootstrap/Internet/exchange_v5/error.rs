use actix_web::http::StatusCode;
use actix_web::{HttpResponse, ResponseError};
use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ExchangeV5Error {
    #[error("Invalid signing payload")]
    InvalidPayload,
    #[error("Malformed JSON body.")]
    MalformedJson,
    #[error("Missing or invalid request fields: {0}")]
    InvalidJsonShape(String),
    #[error("Unsupported action.type `{0}`.")]
    UnsupportedActionType(String),
    #[error("Invalid `signature` shape. Expected hex `r`/`s` and numeric `v`.")]
    InvalidSignature,
    #[error("Invalid `vaultAddress`. Expected a 42-character hexadecimal address.")]
    InvalidVaultAddress,
    #[error("Invalid `expiresAfter`. Expected a positive millisecond timestamp.")]
    InvalidExpiresAfter,
    #[error("Invalid `nonce`. Expected a positive millisecond timestamp.")]
    InvalidNonce,
}

#[derive(Serialize)]
struct ErrorBody<'a> {
    status: &'static str,
    error: &'a str,
}

impl ExchangeV5Error {
    pub fn json(error: serde_json::Error) -> Self {
        if error.is_syntax() || error.is_eof() {
            Self::MalformedJson
        } else {
            Self::InvalidJsonShape(error.to_string())
        }
    }
}

impl ResponseError for ExchangeV5Error {
    fn status_code(&self) -> StatusCode {
        StatusCode::BAD_REQUEST
    }

    fn error_response(&self) -> HttpResponse {
        let message = self.to_string();
        HttpResponse::BadRequest().json(ErrorBody {
            status: "err",
            error: &message,
        })
    }
}
