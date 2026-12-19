use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_json::value::RawValue;

use crate::{BookLevel, Candle, L2BookResponse, RecentTrade};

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
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsEvent {
    AllMids(WsAllMids),
    L2Book(L2BookResponse),
    L2Snapshot(L2BookResponse),
    L2Increment(WsBookDelta),
    L2CompressedIncrement(Value),
    Trades(Vec<RecentTrade>),
    Bbo(WsBbo),
    Candle(Vec<Candle>),
    ActiveAssetCtx(Value),
    ActiveAssetData(Value),
    FastAssetCtxs(Value),
    Pac(Value),
    Sac(Value),
    AllDexsAssetCtxs(Value),
    OutcomeMetaUpdates(Value),
    WebData2(Value),
    WebData3(Value),
    ClearinghouseState(Value),
    SpotState(Value),
    AllDexsClearinghouseState(Value),
    OpenOrders(Value),
    OrderUpdates(Value),
    User(Value),
    UserFills(Value),
    UserFundings(Value),
    UserNonFundingLedgerUpdates(Value),
    Notification(Value),
    TwapStates(Value),
    UserTwapSliceFills(Value),
    UserTwapHistory(Value),
    Unknown {
        channel: String,
        data: Value,
        raw: Value,
    },
}

/// `l2` 频道增量格式。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct WsBookDelta {
    #[serde(rename = "c")]
    pub coin: String,
    #[serde(rename = "t")]
    pub time: u64,
    #[serde(rename = "l")]
    pub levels: [Vec<WsLevelUpdate>; 2],
    #[serde(rename = "r")]
    pub removed: [Vec<usize>; 2],
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct WsAllMids {
    pub mids: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct WsLevelUpdate {
    #[serde(rename = "p")]
    pub px: String,
    #[serde(rename = "s")]
    pub sz: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct WsBbo {
    pub coin: String,
    pub time: u64,
    pub bbo: [Option<BookLevel>; 2],
}

impl WsEvent {
    pub fn from_wire(value: Value) -> Result<Self, serde_json::Error> {
        #[derive(Deserialize)]
        struct Envelope {
            channel: String,
            #[serde(default)]
            data: Value,
        }
        let raw = value.clone();
        let Envelope { channel, data } = serde_json::from_value(value)?;
        Ok(match channel.as_str() {
            "allMids" => Self::AllMids(serde_json::from_value(data)?),
            "l2Book" => Self::L2Book(serde_json::from_value(data)?),
            "l2" => match (data.get("s"), data.get("c"), data.get("u")) {
                (Some(snapshot), None, None) => {
                    Self::L2Snapshot(serde_json::from_value(snapshot.clone())?)
                }
                (None, Some(compressed), None) => Self::L2CompressedIncrement(compressed.clone()),
                (None, None, Some(diff)) => {
                    Self::L2Increment(serde_json::from_value(diff.clone())?)
                }
                _ => Self::Unknown { channel, data, raw },
            },
            "trades" => Self::Trades(serde_json::from_value(data)?),
            "bbo" => Self::Bbo(serde_json::from_value(data)?),
            "candle" => Self::Candle(match data {
                Value::Array(_) => serde_json::from_value(data)?,
                value => vec![serde_json::from_value(value)?],
            }),
            "activeAssetCtx" | "activeSpotAssetCtx" => Self::ActiveAssetCtx(data),
            "activeAssetData" => Self::ActiveAssetData(data),
            "fastAssetCtxs" => Self::FastAssetCtxs(data),
            "pac" => Self::Pac(data),
            "sac" => Self::Sac(data),
            "allDexsAssetCtxs" => Self::AllDexsAssetCtxs(data),
            "outcomeMetaUpdates" => Self::OutcomeMetaUpdates(data),
            "webData2" => Self::WebData2(data),
            "webData3" => Self::WebData3(data),
            "clearinghouseState" => Self::ClearinghouseState(data),
            "spotState" => Self::SpotState(data),
            "allDexsClearinghouseState" => Self::AllDexsClearinghouseState(data),
            "openOrders" => Self::OpenOrders(data),
            "orderUpdates" => Self::OrderUpdates(data),
            "user" | "userEvents" => Self::User(data),
            "userFills" => Self::UserFills(data),
            "userFundings" => Self::UserFundings(data),
            "userNonFundingLedgerUpdates" => Self::UserNonFundingLedgerUpdates(data),
            "notification" => Self::Notification(data),
            "twapStates" => Self::TwapStates(data),
            "userTwapSliceFills" => Self::UserTwapSliceFills(data),
            "userTwapHistory" => Self::UserTwapHistory(data),
            _ => Self::Unknown { channel, data, raw },
        })
    }

    pub fn channel(&self) -> &str {
        match self {
            Self::AllMids(_) => "allMids",
            Self::L2Book(_) => "l2Book",
            Self::L2Snapshot(_) | Self::L2Increment(_) | Self::L2CompressedIncrement(_) => "l2",
            Self::Trades(_) => "trades",
            Self::Bbo(_) => "bbo",
            Self::Candle(_) => "candle",
            Self::ActiveAssetCtx(_) => "activeAssetCtx",
            Self::ActiveAssetData(_) => "activeAssetData",
            Self::FastAssetCtxs(_) => "fastAssetCtxs",
            Self::Pac(_) => "pac",
            Self::Sac(_) => "sac",
            Self::AllDexsAssetCtxs(_) => "allDexsAssetCtxs",
            Self::OutcomeMetaUpdates(_) => "outcomeMetaUpdates",
            Self::WebData2(_) => "webData2",
            Self::WebData3(_) => "webData3",
            Self::ClearinghouseState(_) => "clearinghouseState",
            Self::SpotState(_) => "spotState",
            Self::AllDexsClearinghouseState(_) => "allDexsClearinghouseState",
            Self::OpenOrders(_) => "openOrders",
            Self::OrderUpdates(_) => "orderUpdates",
            Self::User(_) => "user",
            Self::UserFills(_) => "userFills",
            Self::UserFundings(_) => "userFundings",
            Self::UserNonFundingLedgerUpdates(_) => "userNonFundingLedgerUpdates",
            Self::Notification(_) => "notification",
            Self::TwapStates(_) => "twapStates",
            Self::UserTwapSliceFills(_) => "userTwapSliceFills",
            Self::UserTwapHistory(_) => "userTwapHistory",
            Self::Unknown { channel, .. } => channel,
        }
    }
}
