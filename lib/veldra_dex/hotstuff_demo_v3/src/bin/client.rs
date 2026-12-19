use std::io::Write;

use hotstuff_demo_v3::{CommittedExecution, DEFAULT_ADDR, examples};
use rand_core::{OsRng, RngCore};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(20))
        .build()?;
    let url = format!("http://{DEFAULT_ADDR}/commands");
    for cmd in examples(OsRng.next_u64())? {
        let bytes = client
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
            .bytes()
            .await?;
        let receipt = CommittedExecution::from_bytes(&cmd.request_id, bytes.to_vec())
            .map_err(|_| "回执或请求 ID 无效")?;
        writeln!(std::io::stdout(), "{}", std::str::from_utf8(&bytes)?)?;
        if !receipt
            .result(&common_entity::Bump::new())
            .map_err(|_| "回执解码失败")?
            .is_ok()
        {
            return Err("命令执行失败".into());
        }
    }
    Ok(())
}
