use actix_web::http::StatusCode;
use actix_web::{HttpResponse, ResponseError};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum InfoError {
    #[error("Failed to deserialize the JSON body into the target type")]
    Invalid,
    #[error("null")]
    Unavailable,
    #[error("Failed to parse the request body as JSON")]
    Syntax,
    #[error("Expected request with `Content-Type: application/json`")]
    Media,
}

impl ResponseError for InfoError {
    fn status_code(&self) -> StatusCode {
        match self {
            Self::Media => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Self::Invalid => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Unavailable => StatusCode::INTERNAL_SERVER_ERROR,
            Self::Syntax => StatusCode::BAD_REQUEST,
        }
    }
    fn error_response(&self) -> HttpResponse {
        let mut response = HttpResponse::build(self.status_code());
        match self {
            Self::Unavailable => response.json(()),
            _ => response
                .content_type("text/plain; charset=utf-8")
                .body(self.to_string()),
        }
    }
}
