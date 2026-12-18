use std::io::{BufRead, BufReader};
#[test]
#[ignore = "需要 Python SDK 生成的 10 万条样本"]
fn sdk_differential() {
    let file = std::fs::File::open(std::env::var("V5_VECTORS").unwrap()).unwrap();
    let mut count = 0;
    for line in BufReader::new(file).lines() {
        super::check(&line.unwrap());
        count += 1;
    }
    assert_eq!(count, 100_000);
}

#[test]
#[ignore = "需要 Testnet 实时对照记录"]
fn testnet_noop() {
    #[derive(serde::Deserialize)]
    struct Sample {
        signer: String,
        request: super::ExchangeRequestV5,
    }
    let file = std::fs::File::open(std::env::var("V5_TESTNET").unwrap()).unwrap();
    let mut count = 0;
    for line in BufReader::new(file).lines() {
        let sample: Sample = serde_json::from_str(&line.unwrap()).unwrap();
        let recovered =
            super::recover_exchange_request(sample.request, super::Network::Testnet).unwrap();
        assert_eq!(hex::encode(recovered.signer), sample.signer);
        count += 1;
    }
    assert_eq!(count, 2);
}
