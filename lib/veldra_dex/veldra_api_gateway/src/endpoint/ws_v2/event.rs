#![expect(
    clippy::disallowed_methods,
    reason = "离线协议层使用 JSON 编解码、Tokio 宏与同步内存状态，未进入撮合热路径"
)]
use serde_json::{Value, json};

use super::WsV2;
use super::compression::compress;
use crate::application::Output;
pub fn frame(ws: &WsV2, s: &Value, n: u64) -> Output {
    let kind = s["type"].as_str().ok_or("Missing type")?;
    let raw = ws.events.event(s, n)?;
    let data = match kind {
        "pac" | "sac" | "fastAssetCtxs" => compress(raw)?,
        "l2" if n == 0 => json!({"s":raw}),
        "l2" if n % 2 == 1 => json!({"c":compress(raw)?}),
        "l2" => json!({"u":raw}),
        _ => raw,
    };
    let channel = match kind {
        "userEvents" => "user",
        "activeAssetCtx" if s["coin"] == "@0" => "activeSpotAssetCtx",
        _ => kind,
    };
    Ok(json!({"channel":channel,"data":data}))
}

// 用户事件只发送本次新增或状态已变更的记录，避免每个时钟周期重发历史。
pub(super) struct Stream {
    pub request: Value,
    sequence: u64,
    previous: Vec<Value>,
}
fn entries(frame: &mut Value) -> Option<&mut Vec<Value>> {
    let key = match frame["channel"].as_str()? {
        "orderUpdates" => return frame["data"].as_array_mut(),
        "user" | "userFills" => "fills",
        "userNonFundingLedgerUpdates" => "nonFundingLedgerUpdates",
        _ => return None,
    };
    frame["data"][key].as_array_mut()
}
impl Stream {
    pub fn start(request: Value, first: &mut Value) -> Self {
        Self {
            request,
            sequence: 0,
            previous: entries(first).map(|v| v.clone()).unwrap_or_default(),
        }
    }
    pub fn next(&mut self, ws: &WsV2) -> Result<Option<Value>, &'static str> {
        self.sequence += 1;
        let mut event = frame(ws, &self.request, self.sequence)?;
        if let Some(rows) = entries(&mut event) {
            if self.previous == *rows {
                return Ok(None);
            }
            let prior = std::mem::replace(&mut self.previous, rows.clone());
            rows.retain(|v| !prior.contains(v));
            if rows.is_empty() {
                return Ok(None);
            }
        }
        Ok(Some(event))
    }
}
