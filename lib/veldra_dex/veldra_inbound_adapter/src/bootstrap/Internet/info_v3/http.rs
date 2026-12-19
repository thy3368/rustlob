use actix_web::{HttpResponse, web};

use super::{FixtureProvider, InfoError, InfoQueryService};

pub fn configure(cfg: &mut web::ServiceConfig) {
    cfg.route("/info", web::post().to(post))
        .route("/info-v3", web::post().to(post));
}
async fn post(http: actix_web::HttpRequest, body: web::Bytes) -> Result<HttpResponse, InfoError> {
    use actix_web::HttpMessage;
    if !http.content_type().eq_ignore_ascii_case("application/json") {
        return Err(InfoError::Media);
    }
    let req = serde_json::from_str(std::str::from_utf8(&body).map_err(|_| InfoError::Syntax)?)
        .map_err(|e| {
            if e.is_data() {
                InfoError::Invalid
            } else {
                InfoError::Syntax
            }
        })?;
    let response = InfoQueryService(FixtureProvider).query(req)?;
    Ok(HttpResponse::Ok()
        .content_type("application/json")
        .body(response.0))
}
