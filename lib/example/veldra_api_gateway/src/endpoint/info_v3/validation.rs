use serde_json::Value;

use crate::endpoint::{INVALID, address};
pub fn validate(q: &Value) -> Result<(), &'static str> {
    let kind = q["type"].as_str().ok_or(INVALID)?;
    for key in ["user", "builder", "vaultAddress"] {
        if q.get(key)
            .is_some_and(|x| !x.is_null() && !x.as_str().is_some_and(address))
        {
            return Err(INVALID);
        }
    }
    if !q["dex"].is_null() && !q["dex"].is_string()
        || !q["aggregateByTime"].is_null() && !q["aggregateByTime"].is_boolean()
        || !q["endTime"].is_null() && !q["endTime"].is_u64()
    {
        return Err(INVALID);
    }
    let user = q["user"].is_string();
    let coin = q["coin"].is_string();
    let valid = match kind {
        "openOrders"
        | "frontendOpenOrders"
        | "userFills"
        | "userRateLimit"
        | "historicalOrders"
        | "userTwapSliceFills"
        | "twapHistory"
        | "subAccounts"
        | "userVaultEquities"
        | "userRole"
        | "portfolio"
        | "referral"
        | "userFees"
        | "delegations"
        | "delegatorSummary"
        | "delegatorHistory"
        | "delegatorRewards"
        | "userDexAbstraction"
        | "userAbstraction"
        | "borrowLendUserState"
        | "approvedBuilders"
        | "clearinghouseState"
        | "spotClearinghouseState"
        | "spotDeployState"
        | "extraAgents"
        | "userToMultiSigSigners" => user,
        "userFillsByTime"
        | "userFunding"
        | "userNonFundingLedgerUpdates"
        | "userTwapSliceFillsByTime" => user && q["startTime"].is_u64(),
        "maxBuilderFee" => user && q["builder"].is_string(),
        "vaultDetails" => q["vaultAddress"].is_string(),
        "orderStatus" => {
            user && (q["oid"].is_u64()
                || q["oid"].as_str().is_some_and(|s| {
                    s.len() == 34
                        && s.starts_with("0x")
                        && s[2..].bytes().all(|b| b.is_ascii_hexdigit())
                }))
        }
        "fundingHistory" => coin && q["startTime"].is_u64(),
        "l2Book" => {
            coin && (q["nSigFigs"].is_null() || matches!(q["nSigFigs"].as_u64(), Some(2..=5)))
                && (q["mantissa"].is_null()
                    || q["nSigFigs"] == 5 && matches!(q["mantissa"].as_u64(), Some(1 | 2 | 5)))
        }
        "candleSnapshot" => {
            let r = &q["req"];
            r["coin"].is_string()
                && r["interval"]
                    .as_str()
                    .and_then(super::wire::interval)
                    .is_some()
                && r["startTime"].is_u64()
                && r["endTime"].is_u64()
        }
        "perpAnnotation" | "recentTrades" => coin,
        "activeAssetData" => user && coin,
        "perpDexLimits" | "perpDexStatus" => q["dex"].is_string(),
        "borrowLendReserveState" => q["token"].is_u64(),
        "tokenDetails" => q["tokenId"].is_string(),
        "settledOutcome" => q["outcome"].is_u64(),
        "outcomeDeployerLimits" => q["venue"].is_string(),
        "allMids"
        | "meta"
        | "metaAndAssetCtxs"
        | "allBorrowLendReserveStates"
        | "perpDexs"
        | "predictedFundings"
        | "perpsAtOpenInterestCap"
        | "perpDeployAuctionStatus"
        | "allPerpMetas"
        | "perpCategories"
        | "perpConciseAnnotations"
        | "spotMeta"
        | "spotMetaAndAssetCtxs"
        | "spotPairDeployAuctionStatus"
        | "outcomeMeta"
        | "outcomeTemplates"
        | "validatorStats"
        | "exchangeStatus" => true,
        _ => false,
    };
    valid.then_some(()).ok_or(INVALID)
}
