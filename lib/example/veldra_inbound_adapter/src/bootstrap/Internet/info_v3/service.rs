use super::response::{Reply, common, parse, perpetuals as perp, spot};
use super::wire::Address;
use super::{InfoError, InfoRequestV3, InfoResponseV3 as Response};

pub trait InfoQueryProvider {
    fn query(&self, req: InfoRequestV3) -> Reply;
}
pub struct InfoQueryService<P>(pub P);
impl<P: InfoQueryProvider> InfoQueryService<P> {
    pub fn query(&self, req: InfoRequestV3) -> Reply {
        req.validate()?;
        self.0.query(req)
    }
}
pub struct FixtureProvider;

macro_rules! snapshot {
    ($name:literal) => {
        Response::fixed(include_str!(concat!("fixtures/", $name, ".json")))
    };
}
fn sample(user: &Address) -> bool {
    user.0[19] == 1 && user.0[..19] == [0; 19]
}

impl InfoQueryProvider for FixtureProvider {
    fn query(&self, req: InfoRequestV3) -> Reply {
        use InfoRequestV3::*;
        let null = Response::fixed("null");
        let empty = Response::fixed("[]");
        Ok(match req {
            AllMids(q) => return perp::mids(&q.dex),
            OpenOrders(q) | FrontendOpenOrders(q) => {
                perp::market(&q.dex)?;
                empty
            }
            UserFills { user, .. } => {
                if sample(&user) {
                    snapshot!("userFills")
                } else if user.0 == [0; 20] {
                    snapshot!("settlement")
                } else {
                    empty
                }
            }
            UserFillsByTime {
                user,
                start_time,
                end_time,
                ..
            } => {
                if sample(&user)
                    && (start_time..=end_time.unwrap_or(u64::MAX)).contains(&1791244800027)
                {
                    snapshot!("userFills")
                } else {
                    empty
                }
            }
            UserRateLimit(_) => snapshot!("userRateLimit"),
            OrderStatus { .. } => Response::fixed(r#"{"status":"unknownOid"}"#),
            L2Book {
                coin,
                n_sig_figs,
                mantissa,
            } => return common::book(coin, n_sig_figs, mantissa),
            CandleSnapshot { req } => return common::candles(req),
            MaxBuilderFee { .. } => Response::fixed("0"),
            HistoricalOrders(_)
            | UserTwapSliceFills(_)
            | UserVaultEquities(_)
            | Delegations(_)
            | DelegatorHistory(_)
            | DelegatorRewards(_)
            | ApprovedBuilders(_)
            | UserFunding(_)
            | UserNonFundingLedgerUpdates(_)
            | ExtraAgents(_) => empty,
            SubAccounts(_) | UserToMultiSigSigners(_) => null,
            VaultDetails { vault_address, .. } => {
                if hex::encode(vault_address.0) == "dfc24b077bc1425ad1dea75bcb6f8158e10df303" {
                    snapshot!("vault")
                } else {
                    null
                }
            }
            UserRole(q) => {
                if sample(&q.user) || q.user.0 == [0; 20] || q.user.0 == [0x11; 20] {
                    Response::fixed(r#"{"role":"user"}"#)
                } else {
                    Response::fixed(r#"{"role":"missing"}"#)
                }
            }
            Portfolio(q) => {
                if sample(&q.user) {
                    snapshot!("portfolio")
                } else {
                    snapshot!("blankportfolio")
                }
            }
            Referral(q) => {
                if sample(&q.user) {
                    snapshot!("referral")
                } else if q.user.0 == [0; 20] {
                    snapshot!("zeroreferral")
                } else {
                    snapshot!("blankreferral")
                }
            }
            UserFees(_) => snapshot!("userFees"),
            DelegatorSummary(_) => snapshot!("delegatorSummary"),
            UserDexAbstraction(_) => return Err(InfoError::Invalid),
            UserAbstraction(_) => Response::fixed(r#""default""#),
            BorrowLendUserState(_) => snapshot!("borrowLendUserState"),
            BorrowLendReserveState { token } => {
                let rows: Vec<(u32, serde_json::Value)> =
                    parse(include_str!("fixtures/allBorrowLendReserveStates.json"))?;
                return Response::encode(
                    &rows
                        .into_iter()
                        .find(|r| r.0 == token)
                        .ok_or(InfoError::Unavailable)?
                        .1,
                );
            }
            AllBorrowLendReserveStates => snapshot!("allBorrowLendReserveStates"),
            PerpDexs => snapshot!("perpDexs"),
            Meta(q) => return Response::encode(&perp::market(&q.dex)?.0),
            MetaAndAssetCtxs(q) => match q.dex.as_str() {
                "" => snapshot!("metaAndAssetCtxs"),
                "xyz" => snapshot!("hip"),
                _ => return Err(InfoError::Unavailable),
            },
            ClearinghouseState(q) => {
                perp::market(&q.dex)?;
                if sample(&q.user) {
                    snapshot!("clearinghouseState")
                } else {
                    snapshot!("blankclearinghouseState")
                }
            }
            FundingHistory {
                coin,
                start_time,
                end_time,
            } => return perp::funding(coin, start_time, end_time),
            PredictedFundings => snapshot!("predictedFundings"),
            PerpsAtOpenInterestCap(q) => {
                perp::market(&q.dex)?;
                snapshot!("caps")
            }
            PerpDeployAuctionStatus => snapshot!("perpDeployAuctionStatus"),
            ActiveAssetData { user, coin } => return perp::active(user.0, &coin),
            PerpDexLimits { dex } => match dex.as_str() {
                "" => null,
                "xyz" => snapshot!("perpDexLimits"),
                _ => return Err(InfoError::Unavailable),
            },
            PerpDexStatus { dex } => match dex.as_str() {
                "" => snapshot!("wrongDex"),
                "xyz" => snapshot!("perpDexStatus"),
                _ => return Err(InfoError::Unavailable),
            },
            AllPerpMetas => {
                snapshot!("allPerpMetas")
            }
            PerpAnnotation { coin } => {
                perp::asset(&coin)?;
                if coin == "xyz:XYZ100" {
                    snapshot!("xyzAnnotation")
                } else {
                    null
                }
            }
            PerpCategories => snapshot!("perpCategories"),
            PerpConciseAnnotations => snapshot!("perpConciseAnnotations"),
            SpotMeta => return Response::encode(&spot::market()?.0),
            SpotMetaAndAssetCtxs => snapshot!("spotMetaAndAssetCtxs"),
            SpotClearinghouseState(q) => {
                if sample(&q.user) || q.user.0 == [0; 20] || q.user.0 == [0x11; 20] {
                    snapshot!("spotClearinghouseState")
                } else {
                    Response::fixed(r#"{"balances":[]}"#)
                }
            }
            SpotDeployState(_) => snapshot!("spotDeployState"),
            SpotPairDeployAuctionStatus => snapshot!("spotPairDeployAuctionStatus"),
            TokenDetails { token_id } => {
                if hex::encode(token_id.0) == "6d1e7cde53ba9467b783cb7c530ce054" {
                    snapshot!("tokenDetails")
                } else {
                    return Err(InfoError::Unavailable);
                }
            }
            OutcomeMeta => snapshot!("outcomeMeta"),
            OutcomeTemplates => snapshot!("outcomeTemplates"),
            SettledOutcome { outcome } => {
                if outcome == 1 {
                    snapshot!("settledOutcome")
                } else {
                    null
                }
            }
            OutcomeDeployerLimits { venue } => {
                if venue == "out" {
                    snapshot!("outcomeDeployerLimits")
                } else {
                    return Err(InfoError::Unavailable);
                }
            }
        })
    }
}
