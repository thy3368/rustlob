#![expect(
    clippy::disallowed_methods,
    reason = "Info 查询的 serde 解码需要构造集合"
)]

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{Address, Cloid, OrderId, TimestampMs};

/// Info API 查询请求，字段名称与 `/info` wire 协议一致。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum InfoRequest {
    AllMids {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dex: Option<String>,
    },
    Meta {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dex: Option<String>,
    },
    MetaAndAssetCtxs {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dex: Option<String>,
    },
    SpotMeta,
    SpotMetaAndAssetCtxs,
    PerpDexs,
    AllPerpMetas,
    PerpCategories,
    PerpConciseAnnotations,
    PerpDeployAuctionStatus,
    PerpsAtOpenInterestCap,
    PredictedFundings,
    AllBorrowLendReserveStates,
    SpotPairDeployAuctionStatus,
    OutcomeMeta,
    OutcomeTemplates,
    ExchangeStatus,
    ValidatorStats,
    L2Book {
        coin: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        n_sig_figs: Option<u8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mantissa: Option<u8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dex: Option<String>,
    },
    PerpAnnotation {
        coin: String,
    },
    RecentTrades {
        coin: String,
    },
    OpenOrders {
        user: Address,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dex: Option<String>,
    },
    FrontendOpenOrders {
        user: Address,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dex: Option<String>,
    },
    UserFills {
        user: Address,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        aggregate_by_time: Option<bool>,
    },
    UserRateLimit {
        user: Address,
    },
    HistoricalOrders {
        user: Address,
    },
    UserTwapSliceFills {
        user: Address,
    },
    TwapHistory {
        user: Address,
    },
    SubAccounts {
        user: Address,
    },
    UserVaultEquities {
        user: Address,
    },
    UserRole {
        user: Address,
    },
    Portfolio {
        user: Address,
    },
    Referral {
        user: Address,
    },
    UserFees {
        user: Address,
    },
    Delegations {
        user: Address,
    },
    DelegatorSummary {
        user: Address,
    },
    DelegatorHistory {
        user: Address,
    },
    DelegatorRewards {
        user: Address,
    },
    UserDexAbstraction {
        user: Address,
    },
    UserAbstraction {
        user: Address,
    },
    BorrowLendUserState {
        user: Address,
    },
    ApprovedBuilders {
        user: Address,
    },
    ClearinghouseState {
        user: Address,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dex: Option<String>,
    },
    SpotClearinghouseState {
        user: Address,
    },
    SpotDeployState {
        user: Address,
    },
    ExtraAgents {
        user: Address,
    },
    UserToMultiSigSigners {
        user: Address,
    },
    UserFunding {
        user: Address,
        start_time: TimestampMs,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_time: Option<TimestampMs>,
    },
    UserNonFundingLedgerUpdates {
        user: Address,
        start_time: TimestampMs,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_time: Option<TimestampMs>,
    },
    UserFillsByTime {
        user: Address,
        start_time: TimestampMs,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        aggregate_by_time: Option<bool>,
    },
    UserTwapSliceFillsByTime {
        user: Address,
        start_time: TimestampMs,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_time: Option<TimestampMs>,
    },
    FundingHistory {
        coin: String,
        start_time: TimestampMs,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_time: Option<TimestampMs>,
    },
    OrderStatus {
        user: Address,
        oid: OrderIdOrCloid,
    },
    MaxBuilderFee {
        user: Address,
        builder: Address,
    },
    ActiveAssetData {
        user: Address,
        coin: String,
    },
    PerpDexLimits {
        dex: String,
    },
    PerpDexStatus {
        dex: String,
    },
    VaultDetails {
        vault_address: Address,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        user: Option<Address>,
    },
    CandleSnapshot {
        req: CandleRequest,
    },
    TokenDetails {
        token_id: String,
    },
    BorrowLendReserveState {
        token: u64,
    },
    SettledOutcome {
        outcome: u64,
    },
    OutcomeDeployerLimits {
        venue: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum OrderIdOrCloid {
    Oid(OrderId),
    Cloid(Cloid),
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CandleRequest {
    pub coin: String,
    pub interval: String,
    pub start_time: TimestampMs,
    pub end_time: TimestampMs,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderStatusInfo {
    pub status: String,
    #[serde(default)]
    pub order: Option<OrderStatusOrder>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderStatusOrder {
    pub order: OrderDetails,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_timestamp: Option<TimestampMs>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderDetails {
    pub coin: String,
    pub oid: OrderId,
    #[serde(default)]
    pub cloid: Option<Cloid>,
    #[serde(default)]
    pub limit_px: Option<String>,
    #[serde(default)]
    pub sz: Option<String>,
    #[serde(default)]
    pub orig_sz: Option<String>,
    #[serde(default)]
    pub side: Option<String>,
    #[serde(default)]
    pub timestamp: Option<TimestampMs>,
    #[serde(default)]
    pub reduce_only: Option<bool>,
    #[serde(flatten, deserialize_with = "decode_order_extra")]
    pub extra: BTreeMap<String, Box<serde_json::value::RawValue>>,
}

// flatten 缓冲的字段不能直接解码为 RawValue。仅对扩展字段重建 JSON，保留 SDK 的公开类型。
fn decode_order_extra<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, Box<serde_json::value::RawValue>>, D::Error> {
    BTreeMap::<String, serde_json::Value>::deserialize(deserializer)?
        .into_iter()
        .map(|(name, value)| {
            serde_json::value::to_raw_value(&value)
                .map(|raw| (name, raw))
                .map_err(serde::de::Error::custom)
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookLevel {
    pub px: String,
    pub sz: String,
    pub n: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct L2BookResponse {
    pub coin: String,
    pub time: TimestampMs,
    pub levels: [Vec<BookLevel>; 2],
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candle {
    pub t: TimestampMs,
    #[serde(rename = "T")]
    pub end: TimestampMs,
    pub s: String,
    pub i: String,
    pub o: String,
    pub h: String,
    pub l: String,
    pub c: String,
    pub v: String,
    pub n: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentTrade {
    pub coin: String,
    pub time: TimestampMs,
    pub px: String,
    pub sz: String,
    pub side: String,
    #[serde(default)]
    pub tid: Option<u64>,
    #[serde(default)]
    pub hash: Option<String>,
}

/// Info 查询响应的强类型外壳。未在共享协议中固定字段的查询保留原始 JSON，
/// 以便 SDK 继续严格区分有效 JSON 和不匹配的 wire 响应。
#[derive(Debug)]
pub enum InfoResponse {
    AllMids(BTreeMap<String, String>),
    L2Book(L2BookResponse),
    RecentTrades(Vec<RecentTrade>),
    CandleSnapshot(Vec<Candle>),
    OrderStatus(OrderStatusInfo),
    Json(Box<serde_json::value::RawValue>),
}

impl InfoRequest {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::AllMids { .. } => "allMids",
            Self::Meta { .. } => "meta",
            Self::MetaAndAssetCtxs { .. } => "metaAndAssetCtxs",
            Self::SpotMeta => "spotMeta",
            Self::SpotMetaAndAssetCtxs => "spotMetaAndAssetCtxs",
            Self::PerpDexs => "perpDexs",
            Self::AllPerpMetas => "allPerpMetas",
            Self::PerpCategories => "perpCategories",
            Self::PerpConciseAnnotations => "perpConciseAnnotations",
            Self::PerpDeployAuctionStatus => "perpDeployAuctionStatus",
            Self::PerpsAtOpenInterestCap => "perpsAtOpenInterestCap",
            Self::PredictedFundings => "predictedFundings",
            Self::AllBorrowLendReserveStates => "allBorrowLendReserveStates",
            Self::SpotPairDeployAuctionStatus => "spotPairDeployAuctionStatus",
            Self::OutcomeMeta => "outcomeMeta",
            Self::OutcomeTemplates => "outcomeTemplates",
            Self::ExchangeStatus => "exchangeStatus",
            Self::ValidatorStats => "validatorStats",
            Self::L2Book { .. } => "l2Book",
            Self::PerpAnnotation { .. } => "perpAnnotation",
            Self::RecentTrades { .. } => "recentTrades",
            Self::OpenOrders { .. } => "openOrders",
            Self::FrontendOpenOrders { .. } => "frontendOpenOrders",
            Self::UserFills { .. } => "userFills",
            Self::UserRateLimit { .. } => "userRateLimit",
            Self::HistoricalOrders { .. } => "historicalOrders",
            Self::UserTwapSliceFills { .. } => "userTwapSliceFills",
            Self::TwapHistory { .. } => "twapHistory",
            Self::SubAccounts { .. } => "subAccounts",
            Self::UserVaultEquities { .. } => "userVaultEquities",
            Self::UserRole { .. } => "userRole",
            Self::Portfolio { .. } => "portfolio",
            Self::Referral { .. } => "referral",
            Self::UserFees { .. } => "userFees",
            Self::Delegations { .. } => "delegations",
            Self::DelegatorSummary { .. } => "delegatorSummary",
            Self::DelegatorHistory { .. } => "delegatorHistory",
            Self::DelegatorRewards { .. } => "delegatorRewards",
            Self::UserDexAbstraction { .. } => "userDexAbstraction",
            Self::UserAbstraction { .. } => "userAbstraction",
            Self::BorrowLendUserState { .. } => "borrowLendUserState",
            Self::ApprovedBuilders { .. } => "approvedBuilders",
            Self::ClearinghouseState { .. } => "clearinghouseState",
            Self::SpotClearinghouseState { .. } => "spotClearinghouseState",
            Self::SpotDeployState { .. } => "spotDeployState",
            Self::ExtraAgents { .. } => "extraAgents",
            Self::UserToMultiSigSigners { .. } => "userToMultiSigSigners",
            Self::UserFunding { .. } => "userFunding",
            Self::UserNonFundingLedgerUpdates { .. } => "userNonFundingLedgerUpdates",
            Self::UserFillsByTime { .. } => "userFillsByTime",
            Self::UserTwapSliceFillsByTime { .. } => "userTwapSliceFillsByTime",
            Self::FundingHistory { .. } => "fundingHistory",
            Self::OrderStatus { .. } => "orderStatus",
            Self::MaxBuilderFee { .. } => "maxBuilderFee",
            Self::ActiveAssetData { .. } => "activeAssetData",
            Self::PerpDexLimits { .. } => "perpDexLimits",
            Self::PerpDexStatus { .. } => "perpDexStatus",
            Self::VaultDetails { .. } => "vaultDetails",
            Self::CandleSnapshot { .. } => "candleSnapshot",
            Self::TokenDetails { .. } => "tokenDetails",
            Self::BorrowLendReserveState { .. } => "borrowLendReserveState",
            Self::SettledOutcome { .. } => "settledOutcome",
            Self::OutcomeDeployerLimits { .. } => "outcomeDeployerLimits",
        }
    }
}
