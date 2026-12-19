use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_json::value::RawValue;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum WsSubscription {
    #[serde(rename = "allMids")]
    AllMids {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dex: Option<String>,
    },
    #[serde(rename = "l2Book")]
    L2Book {
        coin: String,
        #[serde(rename = "nSigFigs", default, skip_serializing_if = "Option::is_none")]
        n_sig_figs: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mantissa: Option<u32>,
    },
    #[serde(rename = "l2")]
    L2 {
        c: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        s: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        m: Option<u32>,
    },
    #[serde(rename = "trades")]
    Trades { coin: String },
    #[serde(rename = "bbo")]
    Bbo { coin: String },
    #[serde(rename = "candle")]
    Candle { coin: String, interval: String },
    #[serde(rename = "activeAssetCtx")]
    ActiveAssetCtx { coin: String },
    #[serde(rename = "activeAssetData")]
    ActiveAssetData { coin: String, user: String },
    #[serde(rename = "fastAssetCtxs")]
    FastAssetCtxs,
    #[serde(rename = "pac")]
    Pac,
    #[serde(rename = "sac")]
    Sac,
    #[serde(rename = "allDexsAssetCtxs")]
    AllDexsAssetCtxs,
    #[serde(rename = "outcomeMetaUpdates")]
    OutcomeMetaUpdates,
    #[serde(rename = "webData2")]
    WebData2 { user: String },
    #[serde(rename = "webData3")]
    WebData3 { user: String },
    #[serde(rename = "clearinghouseState")]
    ClearinghouseState {
        user: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dex: Option<String>,
    },
    #[serde(rename = "spotState")]
    SpotState {
        user: String,
        #[serde(
            rename = "isPortfolioMargin",
            default,
            skip_serializing_if = "Option::is_none"
        )]
        is_portfolio_margin: Option<bool>,
    },
    #[serde(rename = "allDexsClearinghouseState")]
    AllDexsClearinghouseState { user: String },
    #[serde(rename = "openOrders")]
    OpenOrders {
        user: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        dex: Option<String>,
    },
    #[serde(rename = "orderUpdates")]
    OrderUpdates { user: String },
    #[serde(rename = "userEvents")]
    UserEvents { user: String },
    #[serde(rename = "userFills")]
    UserFills {
        user: String,
        #[serde(
            rename = "aggregateByTime",
            default,
            skip_serializing_if = "Option::is_none"
        )]
        aggregate_by_time: Option<bool>,
    },
    #[serde(rename = "userFundings")]
    UserFundings { user: String },
    #[serde(rename = "userNonFundingLedgerUpdates")]
    UserNonFundingLedgerUpdates { user: String },
    #[serde(rename = "notification")]
    Notification { user: String },
    #[serde(rename = "twapStates")]
    TwapStates {
        user: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        dex: Option<String>,
    },
    #[serde(rename = "userTwapSliceFills")]
    UserTwapSliceFills { user: String },
    #[serde(rename = "userTwapHistory")]
    UserTwapHistory { user: String },
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum WsSubscriptionRequest {
    Typed(WsSubscription),
    Raw(Box<RawValue>),
}
impl From<WsSubscription> for WsSubscriptionRequest {
    fn from(v: WsSubscription) -> Self {
        Self::Typed(v)
    }
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "method", rename_all = "lowercase")]
pub enum WsClientMessage {
    Subscribe { subscription: WsSubscriptionRequest },
    Unsubscribe { subscription: WsSubscriptionRequest },
    Ping,
    Post { id: u64, request: WsPostRequest },
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "lowercase")]
pub enum WsPostRequest {
    Info(Box<RawValue>),
    Action(Box<RawValue>),
}
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct WsEvent {
    pub channel: String,
    #[serde(default)]
    pub data: Value,
    #[serde(default)]
    pub headers: Option<Value>,
}
