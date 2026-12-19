use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use example_veldra_api_gateway::application::{EventSource, InfoProvider, Output};
use serde_json::{Value, json};
use tokio::sync::Mutex;
use tokio::task;

use crate::api_server_v2::info::HotStuffInfoProvider;
pub struct HotStuffEventsSource {
    info: Arc<HotStuffInfoProvider>,
    trades: Mutex<HashMap<(task::Id, String), (Instant, u64)>>,
}
impl HotStuffEventsSource {
    pub fn new(info: Arc<HotStuffInfoProvider>) -> Self {
        Self {
            info,
            trades: Mutex::default(),
        }
    }

    // WsV2 每个连接在单独的升级任务内串行调度，重订阅会重新收到序号 0。
    fn trade_updates(&self, s: &Value, n: u64) -> Output {
        let snapshot = self.info.reader.latest()?;
        let coin = s["coin"].as_str().ok_or("Missing coin")?;
        if !matches!(coin, "@0" | "BTC/USDT") {
            return Err("Unknown market");
        }
        let next = snapshot.state.next_trade_id;
        let task = task::try_id().ok_or("Missing WS task")?;
        let previous = {
            let mut cursors = self.trades.try_lock().map_err(|_| "Trade stream busy")?;
            if n == 0 {
                cursors.retain(|_, (at, _)| at.elapsed() < Duration::from_secs(120));
            }
            cursors.insert((task, s.to_string()), (Instant::now(), next))
        };
        let from = if n == 0 {
            0
        } else {
            previous.ok_or("Trade cursor expired, resubscribe")?.1
        };
        if from == next {
            return Ok(Value::Array(Vec::new()));
        }
        Ok(crate::api_server_v2::info::market::trade_rows(
            &snapshot.state,
            from,
            if n == 0 { 1000 } else { usize::MAX },
        ))
    }
}
impl EventSource for HotStuffEventsSource {
    fn event(&self, s: &Value, n: u64) -> Output {
        let user = &s["user"];
        let query = |kind: &str| {
            let mut q = s.clone();
            q["type"] = json!(kind);
            self.info.query(&q)
        };
        Ok(match s["type"].as_str() {
            Some("allMids") => json!({"mids":query("allMids")?}),
            Some("l2Book") => query("l2Book")?,
            Some("bbo") => {
                let b = query("l2Book")?;
                json!({"coin":"@0","time":b["time"],"bbo":[b["levels"][0][0],b["levels"][1][0]]})
            }
            Some("activeAssetCtx") => {
                json!({"coin":"@0","ctx":query("spotMetaAndAssetCtxs")?[1][0]})
            }
            Some("trades") => self.trade_updates(s, n)?,
            Some("candle") => self
                .info
                .query(&json!({"type":"candleSnapshot","req":s}))?
                .as_array_mut()
                .and_then(Vec::pop)
                .unwrap_or(Value::Null),
            Some("openOrders") => {
                json!({"dex":"","user":user,"orders":query("frontendOpenOrders")?})
            }
            Some("orderUpdates") => query("historicalOrders")?,
            Some("userEvents") => json!({"fills":query("userFills")?}),
            Some("userFills") => json!({"user":user,"isSnapshot":n==0,"fills":query("userFills")?}),
            Some("spotState") if s["isPortfolioMargin"] == false => {
                json!({"user":user,"spotState":query("spotClearinghouseState")?})
            }
            _ => return Err("Unsupported consensus subscription"),
        })
    }
}
