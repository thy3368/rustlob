#![allow(clippy::disallowed_methods, clippy::indexing_slicing)]

use veldra_exchange_protocol::InfoRequest;

#[test]
fn all_verified_info_queries_have_strong_request_types() {
    let rows: Vec<InfoRequest> = serde_json::from_str(include_str!(
        "../../veldra_api_gateway/fixtures/info/queries.json"
    ))
    .expect("fixture queries must deserialize as InfoRequest");
    assert_eq!(rows.len(), 63);
    for request in rows {
        let encoded = serde_json::to_value(&request).expect("request serializes");
        assert_eq!(encoded["type"].as_str(), Some(request.kind()));
        serde_json::from_value::<InfoRequest>(encoded).expect("request round trips");
    }
}
