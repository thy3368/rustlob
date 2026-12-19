//! 本地 testnet 示例。每次只提交一笔订单，查询后保留挂单。
use std::io::Write;
use std::time::Duration;

use example_veldra_api_gateway::Network;
use example_veldra_api_gateway::application::now;
use example_veldra_api_gateway::endpoint::exchange_v5::signing::{digest, recover};
use k256::ecdsa::SigningKey;
use rust_decimal::Decimal;
use serde_json::{Value, json};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn signed_order(buy: bool, price: &str, size: &str, nonce: u64) -> Result<(Value, String)> {
    for amount in [price, size] {
        if Decimal::from_str_exact(amount)? <= Decimal::ZERO {
            return Err("价格和数量必须大于零".into());
        }
    }
    let action = json!({"type":"order","orders":[{
 "a":10000,"b":buy,"p":price,"s":size,"r":false,"t":{"limit":{"tif":"Gtc"}},
 "c":format!("0x{nonce:032x}")
 }],"grouping":"na"});
    // 对应网关默认公开测试账户，私钥为大端整数 1。
    let mut bytes = [0u8; 32];
    bytes[31] = 1;
    let key = SigningKey::from_slice(&bytes)?;
    let hash = digest(&action, Network::Testnet, None, nonce, None)?;
    let (sig, id) = key.sign_prehash_recoverable(&hash)?;
    let signature = json!({"r":format!("0x{:x}",sig.r().to_bytes()),"s":format!("0x{:x}",sig.s().to_bytes()),"v":u16::from(id.to_byte())+27});
    let user = recover(hash, &signature)?;
    Ok((
        json!({"action":action,"nonce":nonce,"signature":signature}),
        user,
    ))
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let (buy, price, size) = match args.as_slice() {
        [] => (true, "100", "1"),
        [side, p, s] if matches!(side.as_str(), "buy" | "sell") => {
            (side == "buy", p.as_str(), s.as_str())
        }
        _ => return Err("用法 gateway_client [buy|sell 价格 数量]".into()),
    };
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20))
        .build()?;
    let nonce = now();
    let (body, user) = signed_order(buy, price, size, nonce)?;
    writeln!(
        std::io::stdout(),
        "BTC/USDT {} {size} @ {price}  cloid=0x{nonce:032x}",
        if buy { "买入" } else { "卖出" }
    )?;
    let receipt: Value = client
        .post("http://127.0.0.1:39006/exchange")
        .json(&body)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    writeln!(std::io::stdout(), "交易回执 {receipt}")?;
    let status = receipt
        .pointer("/response/data/statuses/0")
        .ok_or("网关拒绝请求")?;
    let oid = status
        .pointer("/resting/oid")
        .or_else(|| status.pointer("/filled/oid"))
        .and_then(Value::as_u64)
        .ok_or("下单未成功，请查看回执")?;
    let result: Value = client
        .post("http://127.0.0.1:39006/info")
        .json(&json!({"type":"orderStatus","user":user,"oid":oid}))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    if result.pointer("/order/order/oid").and_then(Value::as_u64) != Some(oid) {
        return Err("未查到已提交订单，请勿重复下单".into());
    }
    let state = result
        .pointer("/order/status")
        .and_then(Value::as_str)
        .ok_or("缺少订单状态")?;
    writeln!(std::io::stdout(), "已确认 oid={oid} status={state}")?;
    Ok(())
}
