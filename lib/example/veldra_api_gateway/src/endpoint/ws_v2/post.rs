#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "离线协议层使用 JSON 编解码、Tokio 宏与同步内存状态，未进入撮合热路径"
)]
use serde_json::{Value, json};

use super::WsV2;
use crate::application::Output;
pub fn post(ws: &WsV2, v: &Value) -> Output {
    let id = v["id"].as_u64().ok_or("Missing post id")?;
    let r = &v["request"];
    let payload = &r["payload"];
    let result = match r["type"].as_str() {
        Some("info") => ws.info.handle(payload),
        Some("action") => {
            let body = serde_json::to_vec(payload).map_err(|_| "Invalid post payload")?;
            ws.exchange.handle_bytes(&body)
        }
        _ => Err("Invalid post request"),
    };
    let response = match result {
        Ok(data) => json!({"type":r["type"],"payload":data}),
        Err(e) => json!({"type":"error","payload":format!("422 Unprocessable Entity: {e}")}),
    };
    Ok(json!({"channel":"post","data":{"id":id,"response":response}}))
}
