use serde::Deserialize;
mod common;
mod perpetuals;
mod spot;
pub use common::*;
pub use perpetuals::*;
pub use spot::*;

#[derive(Debug, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum InfoRequestV3 {
    AllMids(Dex),
    OpenOrders(UserDex),
    FrontendOpenOrders(UserDex),
    UserFills {
        user: Address,
        #[serde(default)]
        aggregate_by_time: bool,
    },
    UserFillsByTime {
        user: Address,
        start_time: u64,
        end_time: Option<u64>,
        #[serde(default)]
        aggregate_by_time: bool,
    },
    UserRateLimit(Account),
    OrderStatus {
        user: Address,
        oid: OrderId,
    },
    L2Book {
        coin: String,
        n_sig_figs: Option<u8>,
        mantissa: Option<u8>,
    },
    CandleSnapshot {
        req: CandleRequest,
    },
    MaxBuilderFee {
        user: Address,
        builder: Address,
    },
    HistoricalOrders(Account),
    UserTwapSliceFills(Account),
    SubAccounts(Account),
    VaultDetails {
        vault_address: Address,
        user: Option<Address>,
    },
    UserVaultEquities(Account),
    UserRole(Account),
    Portfolio(Account),
    Referral(Account),
    UserFees(Account),
    Delegations(Account),
    DelegatorSummary(Account),
    DelegatorHistory(Account),
    DelegatorRewards(Account),
    UserDexAbstraction(Account),
    UserAbstraction(Account),
    BorrowLendUserState(Account),
    BorrowLendReserveState {
        token: u32,
    },
    AllBorrowLendReserveStates,
    ApprovedBuilders(Account),
    PerpDexs,
    Meta(Dex),
    MetaAndAssetCtxs(Dex),
    ClearinghouseState(UserDex),
    UserFunding(UserRange),
    UserNonFundingLedgerUpdates(UserRange),
    FundingHistory {
        coin: String,
        start_time: u64,
        end_time: Option<u64>,
    },
    PredictedFundings,
    PerpsAtOpenInterestCap(Dex),
    PerpDeployAuctionStatus,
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
    AllPerpMetas,
    PerpAnnotation {
        coin: String,
    },
    PerpCategories,
    PerpConciseAnnotations,
    SpotMeta,
    SpotMetaAndAssetCtxs,
    SpotClearinghouseState(Account),
    SpotDeployState(Account),
    SpotPairDeployAuctionStatus,
    TokenDetails {
        token_id: TokenId,
    },
    OutcomeMeta,
    OutcomeTemplates,
    SettledOutcome {
        outcome: u32,
    },
    OutcomeDeployerLimits {
        venue: String,
    },
    ExtraAgents(Account),
    UserToMultiSigSigners(Account),
}
