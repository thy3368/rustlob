// 测试使用固定 JSON 样本，缺字段应直接触发断言失败。文件读取仅用于离线差分。
#![allow(clippy::disallowed_methods, clippy::indexing_slicing)]
use super::*;
mod compatibility;
mod differential;
mod golden;
mod tampering;
const L1: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../tests/exchange_v5/fixtures/l1/sdk.jsonl"
));
const USER: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../tests/exchange_v5/fixtures/user_signed/sdk.jsonl"
));
#[derive(serde::Deserialize)]
struct Vector {
    main: bool,
    request: ExchangeRequestV5,
    pack: Option<String>,
    hash: Option<String>,
    digest: String,
    signer: String,
}
fn check(line: &str) {
    let v: Vector = serde_json::from_str(line).unwrap();
    let network = if v.main {
        Network::Mainnet
    } else {
        Network::Testnet
    };
    if let Some(pack) = v.pack {
        assert_eq!(
            hex::encode(signing::msgpack::encode(&v.request.action).unwrap()),
            pack
        );
        assert_eq!(
            hex::encode(signing::action_hash::compute(&v.request).unwrap()),
            v.hash.unwrap()
        );
    }
    let recovered = recover_exchange_request(v.request, network).unwrap();
    assert_eq!(hex::encode(recovered.digest), v.digest);
    assert_eq!(hex::encode(recovered.signer), v.signer);
}
