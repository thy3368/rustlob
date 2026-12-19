use serde::Serialize;
use serde_json::value::RawValue;

/// 官方订阅参数。仍可通过 [`SubscriptionRequest::Raw`] 使用其他订阅类型。
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type")]
pub enum Subscription {
    #[serde(rename = "notification")]
    Notification { user: String },
    #[serde(rename = "webData3")]
    WebData3 { user: String },
    #[serde(rename = "twapStates")]
    TwapStates { user: String, dex: String },
    #[serde(rename = "clearinghouseState")]
    ClearinghouseState { user: String, dex: String },
    #[serde(rename = "openOrders")]
    OpenOrders { user: String, dex: String },
    #[serde(rename = "candle")]
    Candle { coin: String, interval: String },
    #[serde(rename = "l2Book")]
    L2Book {
        coin: String,
        #[serde(rename = "nSigFigs")]
        #[serde(skip_serializing_if = "Option::is_none")]
        n_sig_figs: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        mantissa: Option<u32>,
    },
    #[serde(rename = "trades")]
    Trades { coin: String },
    #[serde(rename = "orderUpdates")]
    OrderUpdates { user: String },
    #[serde(rename = "userEvents")]
    UserEvents { user: String },
    #[serde(rename = "userFills")]
    UserFills {
        user: String,
        #[serde(rename = "aggregateByTime")]
        #[serde(skip_serializing_if = "Option::is_none")]
        aggregate_by_time: Option<bool>,
    },
    #[serde(rename = "userFundings")]
    UserFundings { user: String },
    #[serde(rename = "userNonFundingLedgerUpdates")]
    UserNonFundingLedgerUpdates { user: String },
    #[serde(rename = "activeAssetCtx")]
    ActiveAssetCtx { coin: String },
    #[serde(rename = "activeAssetData")]
    ActiveAssetData { user: String, coin: String },
    #[serde(rename = "userTwapSliceFills")]
    UserTwapSliceFills { user: String },
    #[serde(rename = "userTwapHistory")]
    UserTwapHistory { user: String },
    #[serde(rename = "bbo")]
    Bbo { coin: String },
    #[serde(rename = "spotState")]
    SpotState {
        user: String,
        #[serde(rename = "isPortfolioMargin")]
        #[serde(skip_serializing_if = "Option::is_none")]
        is_portfolio_margin: Option<bool>,
    },
    #[serde(rename = "allDexsClearinghouseState")]
    AllDexsClearinghouseState { user: String },
    #[serde(rename = "outcomeMetaUpdates")]
    OutcomeMetaUpdates,
    #[serde(rename = "fastAssetCtxs")]
    FastAssetCtxs,
    #[serde(rename = "l2")]
    L2 {
        c: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        s: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        m: Option<u32>,
    },
    #[serde(rename = "pac")]
    Pac,
    #[serde(rename = "sac")]
    Sac,
    #[serde(rename = "allMids")]
    AllMids {
        #[serde(skip_serializing_if = "Option::is_none")]
        dex: Option<String>,
    },
    #[serde(rename = "allDexsAssetCtxs")]
    AllDexsAssetCtxs,
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum SubscriptionRequest {
    Typed(Subscription),
    Raw(Box<RawValue>),
}

impl From<Subscription> for SubscriptionRequest {
    fn from(value: Subscription) -> Self {
        Self::Typed(value)
    }
}

/// 保留调用方传入的 JSON 文本，包括对象字段顺序和显式 null。
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", content = "payload", rename_all = "lowercase")]
pub enum PostRequest {
    Info(Box<RawValue>),
    Action(Box<RawValue>),
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "method", rename_all = "lowercase")]
pub enum ClientMessage {
    Subscribe { subscription: SubscriptionRequest },
    Unsubscribe { subscription: SubscriptionRequest },
    Post { id: u64, request: PostRequest },
    Ping,
}

impl ClientMessage {
    pub fn subscribe(subscription: impl Into<SubscriptionRequest>) -> Self {
        Self::Subscribe {
            subscription: subscription.into(),
        }
    }

    pub fn unsubscribe(subscription: impl Into<SubscriptionRequest>) -> Self {
        Self::Unsubscribe {
            subscription: subscription.into(),
        }
    }
}
