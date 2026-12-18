use std::io::Write;

use hotstuff_demo_v3::{CommittedReceipt, DEFAULT_ADDR, examples};
use rand_core::{OsRng, RngCore};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(20))
        .build()?;
    let url = format!("http://{DEFAULT_ADDR}/commands");
    for cmd in examples(OsRng.next_u64())? {
        let receipt: CommittedReceipt = client
            .post(&url)
            .json(&cmd)
            .send()
            .await
            .map_err(|err| {
                if err.is_connect() {
                    format!("连接服务端 {DEFAULT_ADDR} 失败，请先启动 hotstuff_demo_v3")
                } else {
                    err.to_string()
                }
            })?
            .error_for_status()?
            .json()
            .await?;
        if receipt.request_id != cmd.request_id {
            return Err("返回的请求 ID 不匹配".into());
        }
        writeln!(std::io::stdout(), "{}", serde_json::to_string(&receipt)?)?;
        if !receipt.result.is_ok() {
            return Err("命令执行失败".into());
        }
    }
    Ok(())
}
