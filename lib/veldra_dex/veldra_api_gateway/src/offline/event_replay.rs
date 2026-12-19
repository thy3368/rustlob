#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "离线协议层使用 JSON 编解码、Tokio 宏与同步内存状态，未进入撮合热路径"
)]
use std::sync::Arc;

use serde_json::{Value, json};

use super::query_provider::*;
use crate::InfoV3;
use crate::application::*;
pub struct Replay(pub(super) Arc<Snapshots>);
impl EventSource for Replay {
    fn event(&self, s: &Value, n: u64) -> Output {
        let k = s["type"].as_str().ok_or("Missing subscription")?;
        let u = &s["user"];
        let d = s["dex"].as_str().unwrap_or_default();
        let c = s["coin"].as_str().unwrap_or_default();
        let info = InfoV3::new(self.0.clone());
        let query = |kind: &str| info.handle(&json!({"type":kind,"user":u,"dex":d,"coin":c}));
        let t = TIME + n * 1000;
        let ctxs = || json!([["", contexts("")], ["xyz", contexts("xyz")]]);
        Ok(match k {
            "allMids" => json!({"mids":query("allMids")?}),
            "l2Book" => {
                if n == 0 {
                    return info.handle(s);
                }
                return book(s, n);
            }
            "l2" => {
                let b = book(&json!({"coin":s["c"]}), n)?;
                if n == 0 {
                    return Ok(b);
                }
                let update = |side: usize| {
                    let row = &b["levels"][side][0];
                    json!([{"p":row["px"],"s":row["sz"]}])
                };
                json!({"c":s["c"],"t":t,"l":[update(0),update(1)],"r":[[],[]]})
            }
            "bbo" => {
                let b = book(s, n)?;
                json!({"coin":c,"time":t,"bbo":[b["levels"][0][0],b["levels"][1][0]]})
            }
            "trades" => {
                let mut rows = query("recentTrades")?;
                rows[0]["time"] = json!(t);
                rows[0]["tid"] = json!(n + 1);
                rows[0]["users"] = json!([format!("0x{:040x}", 1), format!("0x{:040x}", 2)]);
                rows
            }
            "candle" => {
                let i = s["interval"].as_str().ok_or("Invalid interval")?;
                let step = crate::endpoint::info_v3::wire::interval(i).ok_or("Invalid interval")?;
                return candle(c, i, TIME / step * step + n * step);
            }
            "activeAssetCtx" => json!({"coin":c,"ctx":context(market(c)?.1,c=="@0")}),
            "activeAssetData" => query(k)?,
            "allDexsAssetCtxs" => json!({"ctxs":ctxs()}),
            "pac" => ctxs(),
            "sac" => json!({"@0":context(25,true)}),
            "fastAssetCtxs" => Value::Object(
                super::ASSETS
                    .iter()
                    .map(|(_, name, px)| {
                        (
                            (*name).to_owned(),
                            json!({"markPx":px.to_string(),"midPx":px.to_string()}),
                        )
                    })
                    .collect(),
            ),
            "orderUpdates" => query("historicalOrders")?,
            "userEvents" => json!({"fills":query("userFills")?}),
            "userFills" => json!({"user":u,"isSnapshot":n==0,"fills":query(k)?}),
            "userFundings" => json!({"user":u,"isSnapshot":n==0,"fundings":[]}),
            "userNonFundingLedgerUpdates" => {
                json!({"user":u,"isSnapshot":n==0,"nonFundingLedgerUpdates":info.handle(&json!({"type":k,"user":u,"startTime":0}))?})
            }
            "openOrders" => json!({"dex":d,"user":u,"orders":query("frontendOpenOrders")?}),
            "clearinghouseState" => json!({"dex":d,"user":u,"clearinghouseState":query(k)?}),
            "allDexsClearinghouseState" => {
                json!({"user":u,"clearinghouseStates":[["",query("clearinghouseState")?],["xyz",info.handle(&json!({"type":"clearinghouseState","user":u,"dex":"xyz"}))?]]})
            }
            "spotState" => json!({"user":u,"spotState":query("spotClearinghouseState")?}),
            "webData2" => {
                json!({"user":u,"clearinghouseState":query("clearinghouseState")?,"openOrders":query("openOrders")?})
            }
            "webData3" => {
                json!({"userState":{"agentAddress":null,"agentValidUntil":null,"serverTime":t,"cumLedger":"0","isVault":false,"user":u}})
            }
            "notification" => json!({"notification":"Offline replay"}),
            "twapStates" => {
                let state = self.0.exchange.state.lock().map_err(|_| "Unavailable")?;
                let states:Vec<_>=state.accounts.get(&u.as_str().unwrap_or_default().to_lowercase()).into_iter().flat_map(|user|&user.twaps).filter_map(|row|{
let w=&row[1];let coin=super::ASSETS.iter().find(|x|x.0==w["a"].as_u64().unwrap_or_default()&&x.1.contains(':')==!d.is_empty())?.1;
Some(json!([row[0],{"coin":coin,"user":u,"side":if w["b"]==true{"B"}else{"A"},"sz":w["s"],"executedSz":"0","executedNtl":"0","minutes":w["m"],"reduceOnly":w["r"],"randomize":w["t"],"timestamp":t}]))
}).collect();
                json!({"user":u,"dex":d,"states":states})
            }
            "userTwapSliceFills" => json!({"user":u,"isSnapshot":n==0,"twapSliceFills":[]}),
            "userTwapHistory" => json!({"user":u,"isSnapshot":n==0,"history":[]}),
            "outcomeMetaUpdates" => json!([]),
            _ => return Err("Invalid subscription"),
        })
    }
}
