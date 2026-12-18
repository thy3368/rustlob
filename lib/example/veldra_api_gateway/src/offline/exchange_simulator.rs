#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::disallowed_types,
    reason = "离线协议层使用 JSON 编解码、Tokio 宏与同步内存状态，未进入撮合热路径"
)]
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::ASSETS;
use crate::application::*;
use crate::endpoint::address;
use crate::{Config, Network};
#[derive(Default)]
pub(super) struct Account {
    pub orders: Vec<Value>,
    pub fills: Vec<Value>,
    pub ledger: Vec<Value>,
    pub stake: u64,
    pub delegated: HashMap<String, u64>,
    pub twaps: Vec<Value>,
    pub multi: Value,
    pub agents: Vec<Value>,
    pub abstraction: Value,
    pub builders: Vec<Value>,
    pub leverage: HashMap<u64, Value>,
    pub subs: Vec<Value>,
    pub scheduled: Option<u64>,
    pub weight: u64,
}
impl Account {
    pub fn expire(&mut self, time: u64) {
        if self.scheduled.is_some_and(|t| t <= time) {
            for row in &mut self.orders {
                if row["status"] == "open" {
                    row["status"] = json!("canceled");
                    row["statusTimestamp"] = json!(self.scheduled)
                }
            }
            self.scheduled = None
        }
    }
    fn find(&self, id: &Value) -> Option<usize> {
        self.orders.iter().position(|row| {
            row["status"] == "open" && (row["order"]["oid"] == *id || row["order"]["cloid"] == *id)
        })
    }
    fn place(&mut self, o: &Value, id: u64, t: u64, replace: Option<usize>) -> Value {
        let Some((_, coin, mid)) = ASSETS.iter().find(|x| o["a"] == x.0) else {
            return json!({"error":"Invalid asset"});
        };
        let price = decimal(&o["p"]);
        let size = decimal(&o["s"]);
        if price <= 0. || size <= 0. {
            return json!({"error":"Invalid price or size"});
        }
        if !o["c"].is_null() && self.find(&o["c"]).is_some_and(|i| Some(i) != replace) {
            return json!({"error":"Duplicate cloid"});
        }
        let buy = o["b"] == true;
        let trigger = o["t"]["trigger"].is_object();
        let cross = !trigger
            && if buy {
                price >= *mid as f64 + 1.
            } else {
                price <= *mid as f64 - 1.
            };
        let tif = &o["t"]["limit"]["tif"];
        if (cross && tif == "Alo") || (!cross && (tif == "Ioc" || tif == "FrontendMarket")) {
            return json!({"error":"Order could not be placed due to time in force"});
        }
        if let Some(i) = replace {
            self.orders[i]["status"] = json!("canceled");
            self.orders[i]["statusTimestamp"] = json!(t)
        }
        let side = if buy { "B" } else { "A" };
        let mut order = json!({"coin":coin,"side":side,"limitPx":o["p"],"sz":if cross{json!("0")}else{o["s"].clone()},"origSz":o["s"],"oid":id,"timestamp":t,"cloid":o["c"],"reduceOnly":o["r"],"isTrigger":trigger,"triggerPx":o["t"]["trigger"]["triggerPx"].as_str().unwrap_or("0"),"triggerCondition":"N/A","children":[],"isPositionTpsl":false,"orderType":if trigger{"Stop Market"}else{"Limit"},"tif":tif});
        if o["c"].is_null() {
            order.as_object_mut().map(|v| v.shift_remove("cloid"));
        }
        self.orders.push(
            json!({"order":order,"status":if cross{"filled"}else{"open"},"statusTimestamp":t}),
        );
        if cross {
            let px = if buy { mid + 1 } else { mid - 1 }.to_string();
            self.fills.push(json!({"coin":coin,"px":px,"sz":o["s"],"side":side,"time":t,"startPosition":"0","dir":if buy{"Open Long"}else{"Open Short"},"closedPnl":"0","hash":format!("0x{id:064x}"),"oid":id,"crossed":true,"fee":"0","tid":id,"feeToken":"USDC"}));
            json!({"filled":{"totalSz":o["s"],"avgPx":px,"oid":id}})
        } else if trigger {
            json!("waitingForTrigger")
        } else {
            json!({"resting":{"oid":id}})
        }
    }
}
fn decimal(v: &Value) -> f64 {
    v.as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|n| n.is_finite())
        .unwrap_or_default()
}
#[derive(Default)]
pub(super) struct State {
    pub accounts: HashMap<String, Account>,
    pub nonces: HashMap<String, BTreeSet<u64>>,
    next: u64,
}
pub struct OfflineExchange {
    config: Config,
    pub(super) state: Mutex<State>,
}
impl OfflineExchange {
    pub fn load(c: &Config) -> std::io::Result<Arc<Self>> {
        if !c.accounts.iter().all(|s| address(s)) {
            return Err(std::io::Error::other("Invalid VELDRA_ACCOUNTS"));
        }
        Ok(Arc::new(Self {
            config: c.clone(),
            state: Mutex::default(),
        }))
    }
}
fn ok(kind: &str, data: Value) -> Value {
    let mut v = json!({"status":"ok","response":{"type":kind}});
    if !data.is_null() {
        v["response"]["data"] = data
    }
    v
}
impl ExchangeExecutor for OfflineExchange {
    fn network(&self) -> Network {
        self.config.network
    }
    fn execute(&self, r: VerifiedAction<'_>) -> Output {
        let a = r.action;
        let kind = a["type"].as_str().ok_or("Invalid action")?;
        let t = now();
        if r.nonce <= t.saturating_sub(172800000) || r.nonce >= t + 86400000 {
            return Err("Invalid nonce");
        }
        let mut state = self.state.lock().map_err(|_| "Offline state unavailable")?;
        let State {
            accounts,
            nonces,
            next,
        } = &mut *state;
        let agent = accounts
            .iter()
            .find(|(_, v)| {
                v.agents.iter().any(|x| {
                    x["address"] == r.signer
                        && x["validUntil"].as_u64().is_some_and(|until| until > t)
                })
            })
            .map(|(k, _)| k.clone());
        if agent.is_some() && crate::endpoint::exchange_v5::signing::is_user(kind) {
            return Err("Agent not authorized");
        }
        let owner = agent.as_ref().unwrap_or(&r.signer);
        if !self.config.accounts.is_empty() && !self.config.accounts.contains(owner) {
            return Err("User or API Wallet does not exist.");
        }
        if kind == "approveAgent" {
            let addr = a["agentAddress"]
                .as_str()
                .ok_or("Invalid agent")?
                .to_lowercase();
            if self.config.accounts.contains(&addr)
                || accounts
                    .iter()
                    .any(|(k, v)| k != owner && v.agents.iter().any(|x| x["address"] == addr))
            {
                return Err("Invalid agent");
            }
        }
        let master = accounts.entry(owner.clone()).or_default();
        if !master.multi.is_null() || !r.cosigners.is_empty() {
            let members = master.multi["authorizedUsers"]
                .as_array()
                .ok_or("Unauthorized multisig")?;
            if r.cosigners.len()
                < (master.multi["threshold"]
                    .as_u64()
                    .ok_or("Invalid threshold")? as usize)
                || !r.cosigners.iter().all(|s| members.iter().any(|v| v == s))
            {
                return Err("Unauthorized multisig");
            }
        }
        if a.get("user")
            .is_some_and(|u| u.as_str().is_none_or(|s| !s.eq_ignore_ascii_case(owner)))
        {
            return Err("Invalid user");
        }
        if let Some(v) = &r.vault
            && !master.subs.iter().any(|s| s["subAccountUser"] == *v)
        {
            return Err("Unauthorized vault");
        }
        let used = nonces.entry(r.signer.clone()).or_default();
        if (used.len() == 100 && used.first().is_some_and(|n| *n >= r.nonce))
            || !used.insert(r.nonce)
        {
            return Err("Invalid nonce: duplicate or too old");
        }
        if used.len() > 100 {
            used.pop_first();
        }
        let user = accounts
            .entry(r.vault.unwrap_or_else(|| owner.clone()))
            .or_default();
        user.expire(t);
        let mut allocate = || {
            *next += 1;
            *next
        };
        match kind {
            "order" | "modify" | "batchModify" | "cancel" | "cancelByCloid" => {
                let cancel = kind.starts_with("cancel");
                let rows = match kind {
                    "order" => &a["orders"],
                    "batchModify" => &a["modifies"],
                    _ => &a["cancels"],
                };
                let items = rows
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or(std::slice::from_ref(a));
                let mut statuses = Vec::with_capacity(items.len());
                for x in items {
                    if kind == "order" {
                        statuses.push(user.place(x, allocate(), t, None));
                        continue;
                    }
                    let id = match kind {
                        "cancel" => &x["o"],
                        "cancelByCloid" => &x["cloid"],
                        _ => &x["oid"],
                    };
                    let asset = match kind {
                        "cancel" => &x["a"],
                        "cancelByCloid" => &x["asset"],
                        _ => &x["order"]["a"],
                    };
                    let Some(i) = user.find(id).filter(|i| {
                        ASSETS
                            .iter()
                            .any(|(n, c, _)| asset == n && user.orders[*i]["order"]["coin"] == *c)
                    }) else {
                        statuses.push(
                            json!({"error":"Order was never placed, already canceled, or filled."}),
                        );
                        continue;
                    };
                    if cancel {
                        user.orders[i]["status"] = json!("canceled");
                        user.orders[i]["statusTimestamp"] = json!(t);
                        statuses.push(json!("success"))
                    } else {
                        statuses.push(user.place(&x["order"], allocate(), t, Some(i)))
                    }
                }
                return Ok(ok(
                    if cancel { "cancel" } else { "order" },
                    json!({"statuses":statuses}),
                ));
            }
            "twapOrder" => {
                let id = allocate();
                let w = &a["twap"];
                if !matches!(w["m"].as_u64(), Some(5..=1440))
                    || decimal(&w["s"]) <= 0.
                    || !ASSETS.iter().any(|x| w["a"] == x.0)
                {
                    return Ok(ok(kind, json!({"status":{"error":"Invalid TWAP"}})));
                }
                user.twaps.push(json!([id, w]));
                return Ok(ok(kind, json!({"status":{"running":{"twapId":id}}})));
            }
            "twapCancel" => {
                let len = user.twaps.len();
                user.twaps.retain(|x| x[0] != a["t"] || x[1]["a"] != a["a"]);
                return Ok(ok(
                    kind,
                    json!({"status":if user.twaps.len()==len{json!({"error":"Unknown TWAP"})}else{json!("success")}}),
                ));
            }
            "scheduleCancel" => {
                if a["time"].as_u64().is_some_and(|n| n < t + 5000) {
                    return Err("Scheduled cancel must be at least 5 seconds ahead");
                }
                user.scheduled = a["time"].as_u64()
            }
            "updateLeverage" => {
                let asset = a["asset"].as_u64().ok_or("Invalid asset")?;
                if !matches!(a["leverage"].as_u64(), Some(1..=40))
                    || !ASSETS.iter().any(|x| x.0 == asset)
                {
                    return Err("Invalid leverage");
                }
                user.leverage.insert(asset,json!({"type":if a["isCross"]==true{"cross"}else{"isolated"},"value":a["leverage"]}));
            }
            "trailingStop" => {
                let coin = ASSETS
                    .iter()
                    .find(|x| a["asset"] == x.0)
                    .ok_or("Invalid asset")?
                    .1;
                if decimal(&a["sz"]) <= 0.
                    || (!a["retracement"]["pct"].is_string() && !a["retracement"]["px"].is_string())
                {
                    return Err("Invalid trailing stop");
                }
                let id = allocate();
                user.orders.push(json!({"order":{"coin":coin,"oid":id,"timestamp":t,"orderType":"Trailing Stop","side":if a["isBuy"]==true{"B"}else{"A"},"limitPx":"0","isTrigger":true,"triggerPx":a["activationPx"].as_str().unwrap_or("0"),"sz":a["sz"],"origSz":a["sz"],"reduceOnly":a["reduceOnly"],"children":[],"isPositionTpsl":false,"triggerCondition":"N/A"},"status":"open","statusTimestamp":t}));
                return Ok(ok(kind, json!({"oid":id})));
            }
            "usdSend" | "spotSend" | "withdraw3" | "sendAsset" | "agentSendAsset"
            | "usdClassTransfer" | "sendToEvmWithData" => {
                let amount = a["amount"].as_str().ok_or("Invalid amount")?;
                if !amount
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse::<f64>().ok())
                    .is_some_and(|n| n.is_finite() && n > 0.)
                {
                    return Err("Invalid amount");
                }
                let delta = match kind {
                    "usdClassTransfer" => {
                        json!({"type":"accountClassTransfer","usdc":amount,"toPerp":a["toPerp"]})
                    }
                    "withdraw3" => {
                        json!({"type":"withdraw","usdc":amount,"nonce":r.nonce,"fee":"0"})
                    }
                    "usdSend" => {
                        json!({"type":"internalTransfer","usdc":amount,"user":owner,"destination":a["destination"],"fee":"0"})
                    }
                    _ => {
                        json!({"type":"send","token":a["token"],"amount":amount,"user":owner,"destination":a["destination"],"sourceDex":a["sourceDex"],"destinationDex":a["destinationDex"],"fee":"0"})
                    }
                };
                user.ledger
                    .push(json!({"time":t,"hash":format!("0x{:064x}",r.nonce),"delta":delta}));
            }
            "cDeposit" | "cDeposit2" | "cWithdraw" | "tokenDelegate" => {
                let amount = a["wei"]
                    .as_u64()
                    .filter(|v| *v > 0)
                    .ok_or("Invalid amount")?;
                match kind {
                    "cDeposit" | "cDeposit2" => {
                        user.stake = user.stake.checked_add(amount).ok_or("Invalid deposit")?
                    }
                    "cWithdraw" => {
                        user.stake = user.stake.checked_sub(amount).ok_or("Insufficient stake")?
                    }
                    _ => {
                        let validator = a["validator"]
                            .as_str()
                            .ok_or("Invalid validator")?
                            .to_lowercase();
                        let current = user.delegated.get(&validator).copied().unwrap_or_default();
                        let (from, to) = if a["isUndelegate"] == true {
                            (current, user.stake)
                        } else {
                            (user.stake, current)
                        };
                        let left = from.checked_sub(amount).ok_or("Insufficient stake")?;
                        let total = to.checked_add(amount).ok_or("Invalid delegation")?;
                        let (stake, delegated) = if a["isUndelegate"] == true {
                            (total, left)
                        } else {
                            (left, total)
                        };
                        user.stake = stake;
                        user.delegated.insert(validator, delegated);
                    }
                }
            }
            "userDexAbstraction" | "agentEnableDexAbstraction" => {
                user.abstraction = json!(if a["enabled"] == false {
                    "disabled"
                } else {
                    "dexAbstraction"
                })
            }
            "approveAgent" => {
                let addr = a["agentAddress"]
                    .as_str()
                    .ok_or("Invalid agent")?
                    .to_lowercase();
                if addr == *owner {
                    return Err("Invalid agent");
                }
                user.agents.retain(|x| x["name"] != a["agentName"]);
                user.agents.push(
                    json!({"address":addr,"name":a["agentName"],"validUntil":t+15552000000u64}),
                )
            }
            "approveBuilderFee" => {
                let fee = a["maxFeeRate"]
                    .as_str()
                    .and_then(|s| s.strip_suffix('%'))
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|f| (0.0..=1.0).contains(f))
                    .ok_or("Invalid fee")?;
                user.builders.retain(|x| x[0] != a["builder"]);
                user.builders
                    .push(json!([a["builder"], (fee * 1000.).round() as u64]))
            }
            "createSubAccount" => {
                let addr = format!("0x{:040x}", allocate());
                user.subs
                    .push(json!({"subAccountUser":addr,"master":owner,"name":a["name"]}));
                return Ok(ok("createSubAccount", json!(addr)));
            }
            "convertToMultiSigUser" => {
                let m: Value =
                    serde_json::from_str(a["signers"].as_str().ok_or("Invalid signers")?)
                        .map_err(|_| "Invalid signers")?;
                let users = m["authorizedUsers"].as_array().ok_or("Invalid users")?;
                if users.is_empty() && m["threshold"] == 0 {
                    user.multi = Value::Null
                } else {
                    if !users.iter().all(|v| v.as_str().is_some_and(address))
                        || !m["threshold"]
                            .as_u64()
                            .is_some_and(|n| n > 0 && n <= users.len() as u64)
                    {
                        return Err("Invalid threshold");
                    }
                    user.multi = m
                }
            }
            "userSetAbstraction" | "agentSetAbstraction" => {
                user.abstraction = json!(match a["abstraction"].as_str() {
                    Some("i" | "disabled") => "disabled",
                    Some("u" | "unifiedAccount") => "unifiedAccount",
                    Some("p" | "portfolioMargin") => "portfolioMargin",
                    _ => return Err("Invalid abstraction"),
                })
            }
            "reserveRequestWeight" => {
                user.weight = user
                    .weight
                    .saturating_add(a["weight"].as_u64().unwrap_or_default())
            }
            _ => {}
        }
        Ok(ok("default", Value::Null))
    }
}
