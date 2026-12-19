use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::WsV2;
use crate::endpoint::address;
use crate::endpoint::info_v3::wire::interval;
pub struct Limits {
    start: Instant,
    opens: usize,
    messages: usize,
    connections: usize,
    subscriptions: usize,
    users: HashMap<String, usize>,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            start: Instant::now(),
            opens: 0,
            messages: 0,
            connections: 0,
            subscriptions: 0,
            users: HashMap::with_capacity(10),
        }
    }
}
impl Limits {
    fn refresh(&mut self) {
        if self.start.elapsed() >= Duration::from_secs(60) {
            self.start = Instant::now();
            self.opens = 0;
            self.messages = 0
        }
    }
    fn release(&mut self, s: &Value) {
        self.subscriptions -= 1;
        if let Some(u) = s["user"].as_str() {
            let key = u.to_lowercase();
            if let Some(n) = self.users.get_mut(&key) {
                *n -= 1;
                if *n == 0 {
                    self.users.remove(&key);
                }
            }
        }
    }
}
pub struct Connection {
    pub ws: WsV2,
    ip: IpAddr,
    pub active: Vec<super::event::Stream>,
}
impl Connection {
    pub fn open(ws: WsV2, ip: IpAddr) -> Option<Self> {
        {
            let mut all = ws.limits.lock().ok()?;
            all.retain(|_, v| v.connections > 0 || v.start.elapsed().as_secs() < 60);
            let l = all.entry(ip).or_default();
            l.refresh();
            if l.opens >= 30 || l.connections >= 10 {
                return None;
            }
            l.opens += 1;
            l.connections += 1;
        }
        Some(Self {
            ws,
            ip,
            active: Vec::with_capacity(4),
        })
    }
    pub fn permitted(&self) -> bool {
        let Ok(mut all) = self.ws.limits.lock() else {
            return false;
        };
        let l = all.entry(self.ip).or_default();
        l.refresh();
        l.messages += 1;
        l.messages <= 2000
    }
    pub fn change(&mut self, s: &Value, add: bool) -> Result<Option<Value>, &'static str> {
        let index = self.active.iter().position(|stream| stream.request == *s);
        if !add {
            let i = index.ok_or("Subscription not found")?;
            self.ws
                .limits
                .lock()
                .map_err(|_| "Unavailable")?
                .entry(self.ip)
                .or_default()
                .release(s);
            self.active.remove(i);
            return Ok(None);
        }
        if index.is_some() {
            return Err("Already subscribed");
        }
        validate(s)?;
        let mut first = super::event::frame(&self.ws, s, 0)?;
        let mut all = self.ws.limits.lock().map_err(|_| "Unavailable")?;
        let l = all.entry(self.ip).or_default();
        if l.subscriptions >= 1000 {
            return Err("Too many subscriptions");
        }
        if let Some(u) = s["user"].as_str() {
            let key = u.to_lowercase();
            if !l.users.contains_key(&key) && l.users.len() >= 10 {
                return Err("Too many users");
            }
            *l.users.entry(key).or_default() += 1;
        }
        l.subscriptions += 1;
        self.active
            .push(super::event::Stream::start(s.clone(), &mut first));
        Ok(Some(first))
    }
}
impl Drop for Connection {
    fn drop(&mut self) {
        if let Ok(mut all) = self.ws.limits.lock()
            && let Some(l) = all.get_mut(&self.ip)
        {
            l.connections -= 1;
            for stream in &self.active {
                let s = &stream.request;
                l.release(s)
            }
        }
    }
}
fn validate(s: &Value) -> Result<(), &'static str> {
    let user = s["user"].as_str().is_some_and(address);
    let coin = s["coin"].is_string();
    let valid = match s["type"].as_str().unwrap_or_default() {
        "allMids" | "fastAssetCtxs" | "pac" | "sac" | "allDexsAssetCtxs" | "outcomeMetaUpdates" => {
            true
        }
        "l2" => s["c"].is_string(),
        "l2Book" | "trades" | "bbo" | "activeAssetCtx" => coin,
        "candle" => coin && s["interval"].as_str().and_then(interval).is_some(),
        "activeAssetData" => coin && user,
        "spotState" => user && s["isPortfolioMargin"].is_boolean(),
        "webData2"
        | "webData3"
        | "clearinghouseState"
        | "openOrders"
        | "orderUpdates"
        | "userEvents"
        | "userFills"
        | "userFundings"
        | "userNonFundingLedgerUpdates"
        | "twapStates"
        | "userTwapSliceFills"
        | "userTwapHistory"
        | "notification"
        | "allDexsClearinghouseState" => user,
        _ => false,
    };
    (valid
        && (s["dex"].is_null() || matches!(s["dex"].as_str(), Some("" | "xyz")))
        && (s["aggregateByTime"].is_null() || s["aggregateByTime"].is_boolean()))
    .then_some(())
    .ok_or("Invalid subscription")
}
