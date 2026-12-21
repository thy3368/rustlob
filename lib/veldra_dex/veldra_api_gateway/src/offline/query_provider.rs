#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "离线协议层使用 JSON 编解码、Tokio 宏与同步内存状态，未进入撮合热路径"
)]
use std::sync::Arc;

use serde_json::{Value, json};

use super::exchange_simulator::Account;
use super::{ASSETS, OfflineExchange};
use crate::application::*;
use crate::endpoint::INVALID;
use crate::endpoint::info_v3::response::basic_order;
use crate::endpoint::info_v3::wire::interval;
pub(super) const TIME: u64 = 1767225600000;
pub(super) struct Snapshots {
    pub exchange: Arc<OfflineExchange>,
    spot: Value,
}
pub(super) fn market(coin: &str) -> Result<(u64, u64), &'static str> {
    ASSETS
        .iter()
        .find(|x| x.1 == coin)
        .map(|x| (x.0, x.2))
        .ok_or("Invalid coin")
}
pub(super) fn context(mid: u64, spot: bool) -> Value {
    let mut c = json!({"dayNtlVlm":"10000","dayBaseVlm":"10","prevDayPx":(mid-1).to_string(),"markPx":mid.to_string(),"midPx":mid.to_string()});
    if spot {
        c["coin"] = json!("@0");
        c["circulatingSupply"] = json!("1000000");
        c["totalSupply"] = json!("1000000")
    } else {
        c["funding"] = json!("0.00001");
        c["premium"] = json!("0");
        c["openInterest"] = json!("100");
        c["oraclePx"] = json!(mid.to_string());
        c["impactPxs"] = json!([(mid - 1).to_string(), (mid + 1).to_string()])
    }
    c
}
fn meta(dex: &str) -> Value {
    let rows:Vec<_>=ASSETS.iter().filter(|x|x.0!=10000&&x.1.contains(':')==!dex.is_empty()).map(|x|json!({"name":x.1,"szDecimals":if x.0==0{5}else{4},"maxLeverage":40,"marginTableId":40})).collect();
    json!({"universe":rows,"marginTables":[[40,{"description":"40x","marginTiers":[{"lowerBound":"0","maxLeverage":40}]}]],"collateralToken":0})
}
pub(super) fn contexts(dex: &str) -> Value {
    Value::Array(
        ASSETS
            .iter()
            .filter(|x| x.0 != 10000 && x.1.contains(':') == !dex.is_empty())
            .map(|x| context(x.2, false))
            .collect(),
    )
}
pub(super) fn book(q: &Value, seq: u64) -> Output {
    let coin = q["coin"].as_str().ok_or(INVALID)?;
    let (_, mid) = market(coin)?;
    let step = if let Some(n) = q["nSigFigs"].as_u64() {
        10u64.pow((mid.ilog10() + 1).saturating_sub(n as u32)) * q["mantissa"].as_u64().unwrap_or(1)
    } else {
        1
    };
    let side = |bid: bool| {
        let mut rows = Vec::with_capacity(20);
        for i in 1..=20 {
            let raw = if bid { mid - i } else { mid + i };
            let px = if bid {
                raw / step * step
            } else {
                raw.div_ceil(step) * step
            };
            let px = px.to_string();
            let size = if i == 1 { 1 + seq % 5 } else { 1 };
            if let Some(last) = rows.last_mut().filter(|v: &&mut Value| v["px"] == px) {
                last["n"] = json!(last["n"].as_u64().unwrap_or(0) + 1);
                last["sz"] = json!(
                    (last["sz"]
                        .as_str()
                        .and_then(|s| s.parse::<u64>().ok())
                        .unwrap_or_default()
                        + size)
                        .to_string()
                )
            } else {
                rows.push(json!({"px":px,"sz":size.to_string(),"n":1}))
            }
        }
        rows
    };
    Ok(json!({"coin":coin,"time":TIME+seq*1000,"levels":[side(true),side(false)]}))
}
pub(super) fn candle(coin: &str, i: &str, t: u64) -> Output {
    let step = interval(i).ok_or(INVALID)?;
    let (_, mid) = market(coin)?;
    Ok(
        json!({"t":t,"T":t+step-1,"s":coin,"i":i,"o":mid.to_string(),"h":(mid+1).to_string(),"l":(mid-1).to_string(),"c":(mid+t/step%2).to_string(),"v":"10","n":3}),
    )
}
fn candles(r: &Value) -> Output {
    let i = r["interval"].as_str().ok_or(INVALID)?;
    let step = interval(i).ok_or(INVALID)?;
    let coin = r["coin"].as_str().ok_or(INVALID)?;
    market(coin)?;
    let end = r["endTime"].as_u64().ok_or(INVALID)?.min(TIME);
    let start = r["startTime"].as_u64().ok_or(INVALID)?;
    if start > end {
        return Ok(json!([]));
    }
    let first = (start / step).max((TIME / step).saturating_sub(4999));
    (first..=end / step)
        .map(|n| candle(coin, i, n * step))
        .collect::<Result<Vec<_>, _>>()
        .map(Value::Array)
}
fn clearing() -> Value {
    let summary =
        json!({"accountValue":"0","totalNtlPos":"0","totalRawUsd":"0","totalMarginUsed":"0"});
    json!({"marginSummary":summary,"crossMarginSummary":summary,"crossMaintenanceMarginUsed":"0","withdrawable":"0","assetPositions":[],"time":TIME})
}
fn tokens(wei: u128) -> String {
    format!("{}.{:08}", wei / 100000000, wei % 100000000)
}
fn reserve() -> Value {
    json!({"borrowYearlyRate":"0.05","supplyYearlyRate":"0","balance":"1000","utilization":"0","oraclePx":"1","ltv":"0.8","totalSupplied":"1000","totalBorrowed":"0"})
}
impl Snapshots {
    pub fn load(exchange: Arc<OfflineExchange>) -> std::io::Result<Self> {
        Ok(Self {
            exchange,
            spot: serde_json::from_str(include_str!("../../fixtures/info/spot.json"))?,
        })
    }
    fn account(&self, q: &Value, k: &str, dex: &str, coin: &str) -> Output {
        let addr = q["user"].as_str().ok_or(INVALID)?.to_lowercase();
        let mut state = self.exchange.state.lock().map_err(|_| "Unavailable")?;
        let used = state.nonces.get(&addr).map_or(0, |n| n.len());
        let mut empty = Account::default();
        let user = state.accounts.get_mut(&addr).unwrap_or(&mut empty);
        user.expire(now());
        Ok(match k {
            "openOrders" | "frontendOpenOrders" => Value::Array(
                user.orders
                    .iter()
                    .rev()
                    .filter(|v| {
                        v["status"] == "open"
                            && v["order"]["coin"]
                                .as_str()
                                .is_some_and(|s| s.contains(':') == !dex.is_empty())
                    })
                    .map(|v| {
                        if k == "openOrders" {
                            basic_order(v["order"].clone())
                        } else {
                            v["order"].clone()
                        }
                    })
                    .collect(),
            ),
            "historicalOrders" => {
                Value::Array(user.orders.iter().rev().take(2000).cloned().collect())
            }
            "orderStatus" => user
                .orders
                .iter()
                .rev()
                .find(|v| v["order"]["oid"] == q["oid"] || v["order"]["cloid"] == q["oid"])
                .map(|v| json!({"status":"order","order":v}))
                .unwrap_or(json!({"status":"unknownOid"})),
            "userFills" | "userFillsByTime" => {
                let start = q["startTime"].as_u64().unwrap_or(0);
                let end = q["endTime"].as_u64().unwrap_or(u64::MAX);
                let mut rows: Vec<_> = user
                    .fills
                    .iter()
                    .rev()
                    .take(10000)
                    .filter(|x| {
                        x["time"]
                            .as_u64()
                            .is_some_and(|t| (start..=end).contains(&t))
                    })
                    .take(2000)
                    .cloned()
                    .collect();
                if k == "userFillsByTime" {
                    rows.reverse()
                }
                Value::Array(rows)
            }
            "subAccounts" => {
                if user.subs.is_empty() {
                    Value::Null
                } else {
                    json!(user.subs)
                }
            }
            "approvedBuilders" => {
                Value::Array(user.builders.iter().map(|v| v[0].clone()).collect())
            }
            "maxBuilderFee" => user
                .builders
                .iter()
                .find(|v| v[0] == q["builder"])
                .map(|v| v[1].clone())
                .unwrap_or(json!(0)),
            "userToMultiSigSigners" => user.multi.clone(),
            "extraAgents" => json!(user.agents),
            "userAbstraction" => json!(user.abstraction.as_str().unwrap_or("default")),
            "userDexAbstraction" => json!(user.abstraction == "dexAbstraction"),
            "activeAssetData" => {
                let (id, mid) = market(coin)?;
                json!({"user":addr,"coin":coin,"leverage":user.leverage.get(&id).cloned().unwrap_or(json!({"type":"cross","value":1})),"maxTradeSzs":["0","0"],"availableToTrade":["0","0"],"markPx":mid.to_string()})
            }
            "userRateLimit" => {
                json!({"cumVlm":"0","nRequestsUsed":used,"nRequestsCap":10000,"nRequestsSurplus":user.weight})
            }
"userNonFundingLedgerUpdates"=>{
let start=q["startTime"].as_u64().ok_or(INVALID)?;
let end=q["endTime"].as_u64().unwrap_or(u64::MAX);
Value::Array(user.ledger.iter().filter(|v|v["time"].as_u64().is_some_and(|t|(start..=end).contains(&t))).take(500).cloned().collect())
}
"delegatorSummary"=>json!({"delegated":tokens(user.delegated.values().map(|v|*v as u128).sum()),"undelegated":tokens(user.stake as u128),"totalPendingWithdrawal":"0","nPendingWithdrawals":0}),
"delegations"=>Value::Array(user.delegated.iter().filter(|(_,amount)|**amount>0).map(|(validator,amount)|json!({"validator":validator,"amount":tokens(*amount as u128),"lockedUntilTimestamp":0})).collect()),
            "userRole" => {
                json!({"role":if state.accounts.contains_key(&addr){"user"}else{"missing"}})
            }
            _ => return Err(INVALID),
        })
    }
}
impl InfoProvider for Snapshots {
    fn query(&self, q: &Value) -> Output {
        let kind = q["type"].as_str().ok_or(INVALID)?;
        let dex = q["dex"].as_str().unwrap_or("");
        if !matches!(dex, "" | "xyz") {
            return Err("Invalid dex");
        }
        let coin = q["coin"].as_str().unwrap_or_default();
        let result=match kind{
"allMids"=>Value::Object(ASSETS.iter().filter(|x|x.1.contains(':')==!dex.is_empty()).map(|x|(x.1.into(),json!(x.2.to_string()))).collect()),
"meta"=>meta(dex),"metaAndAssetCtxs"=>json!([meta(dex),contexts(dex)]),
"allPerpMetas"=>json!([meta(""),meta("xyz")]),
"spotMeta"=>self.spot.clone(),"spotMetaAndAssetCtxs"=>json!([self.spot,[context(25,true)]]),
"l2Book"=>return book(q,0),"candleSnapshot"=>return candles(&q["req"]),
"recentTrades"=>json!([{"coin":coin,"time":TIME,"px":market(coin)?.1.to_string(),"sz":"1","side":"B","tid":1,"users":[format!("0x{:040x}",1),format!("0x{:040x}",2)],"hash":format!("0x{:064x}",1)}]),
"fundingHistory"=>{market(coin)?;let start=q["startTime"].as_u64().ok_or(INVALID)?;let end=q["endTime"].as_u64().unwrap_or(TIME);
Value::Array((0..500).rev().map(|n|TIME-n*3600000).filter(|t|(start..=end).contains(t)).map(|t|json!({"coin":coin,"time":t,"fundingRate":"0.00001","premium":"0"})).collect())}
"predictedFundings"=>Value::Array(["BTC","ETH","xyz:XYZ"].iter().map(|c|json!([c,[["HlPerp",{"fundingRate":"0.00001","nextFundingTime":TIME+3600000}]]])).collect()),
"clearinghouseState"=>clearing(),"spotClearinghouseState"=>json!({"balances":[]}),
"perpDexs"=>json!([null,{"name":"xyz","fullName":"XYZ","deployer":format!("0x{:040x}",1),"oracleUpdater":null,"feeRecipient":null,"assetToStreamingOiCap":[],"subDeployers":[]}]),
"perpDexLimits"=>json!({"totalOiCap":"1000000","oiSzCapPerPerp":"1000000","maxTransferNtl":"100000","coinToOiCap":[]}),
"perpDexStatus"=>json!({"totalNetDeposit":"0"}),
"perpAnnotation"=>{market(coin)?;json!({"category":"other","description":coin})},
"perpCategories"=>json!([["xyz:XYZ","other"]]),"perpConciseAnnotations"=>json!([["xyz:XYZ",{"category":"other","keywords":[]}]]),
"perpDeployAuctionStatus"|"spotPairDeployAuctionStatus"=>json!({"startTimeSeconds":TIME/1000,"durationSeconds":111600,"startGas":"500","currentGas":"100","endGas":null}),
"spotDeployState"=>json!({"states":[],"gasAuction":self.query(&json!({"type":"spotPairDeployAuctionStatus"}))?}),
"tokenDetails"=>self.spot["tokens"].as_array().and_then(|xs|xs.iter().find(|v|v["tokenId"]==q["tokenId"])).map(|v|json!({"name":v["name"],"maxSupply":"1000000","totalSupply":"1000000","circulatingSupply":"1000000","szDecimals":v["szDecimals"],"weiDecimals":v["weiDecimals"],"genesis":null,"deployTime":null,"deployGas":null,"deployer":null,"nonCirculatingUserBalances":[]})).unwrap_or(Value::Null),
"outcomeMeta"=>json!({"outcomes":[],"questions":[]}),"outcomeDeployerLimits"=>json!({"nDailyOutcomesRemaining":50,"nActiveOutcomesRemaining":14}),
"settledOutcome"|"vaultDetails"=>Value::Null,

"borrowLendUserState"=>json!({"tokenToState":[],"health":null}),
"borrowLendReserveState"=>if q["token"]==0{reserve()}else{Value::Null},
"allBorrowLendReserveStates"=>json!([[0,reserve()]]),
"referral"=>json!({"referredBy":null,"cumVlm":"0","unclaimedRewards":"0","claimedRewards":"0","referrerState":{"stage":"needToCreateCode"},"rewardHistory":[]}),
"userFees"=>json!({"dailyUserVlm":[],"feeSchedule":{"cross":"0.00045","add":"0.00015","spotCross":"0.0007","spotAdd":"0.0004","tiers":{"vip":[],"mm":[]},"referralDiscount":"0.04","stakingDiscountTiers":[]},"userCrossRate":"0.00045","userAddRate":"0.00015","userSpotCrossRate":"0.0007","userSpotAddRate":"0.0004","activeReferralDiscount":"0","trial":null,"feeTrialReward":"0","nextTrialAvailableTimestamp":null,"stakingLink":null}),
"portfolio"=>Value::Array(["day","week","month","allTime","perpDay","perpWeek","perpMonth","perpAllTime"].iter().map(|s|json!([s,{"accountValueHistory":[[TIME,"0"]],"pnlHistory":[[TIME,"0"]],"vlm":"0"}])).collect()),
"exchangeStatus"=>json!({"specialStatuses":[]}),
"perpsAtOpenInterestCap"|"userFunding"|"userVaultEquities"|"outcomeTemplates"|"delegatorHistory"|"delegatorRewards"|"userTwapSliceFills"|"userTwapSliceFillsByTime"|"twapHistory"|"validatorStats"=>json!([]),
_=>return self.account(q,kind,dex,coin)
};
        Ok(result)
    }
}
