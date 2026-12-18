use actix_web::{HttpResponse, Scope, web};

use super::{ExchangeV5Error, Network, service};

pub fn build_exchange_v5_scope(network: Network) -> Scope {
    web::scope("/exchange-v5")
        .app_data(web::Data::new(network))
        .route("", web::post().to(post))
}
async fn post(
    body: web::Bytes,
    network: web::Data<Network>,
) -> Result<HttpResponse, ExchangeV5Error> {
    let mut decoder = serde_json::Deserializer::from_slice(&body);
    let request = serde::Deserialize::deserialize(&mut decoder).map_err(ExchangeV5Error::json)?;
    decoder.end().map_err(ExchangeV5Error::json)?;
    Ok(HttpResponse::Ok().json(service::simulate(request, **network)?))
}
