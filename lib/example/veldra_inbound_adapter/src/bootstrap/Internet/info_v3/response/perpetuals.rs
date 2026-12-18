use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use super::{InfoError, InfoResponseV3 as Response, Reply, parse};

#[derive(Deserialize, Serialize)]
pub(crate) struct Asset {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index: Option<usize>,
    #[serde(flatten)]
    attributes: BTreeMap<String, serde_json::Value>,
}
#[derive(Deserialize, Serialize)]
pub(crate) struct Meta {
    pub universe: Vec<Asset>,
    #[serde(flatten)]
    attributes: BTreeMap<String, serde_json::Value>,
}
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Context {
    pub mid_px: Option<String>,
    pub mark_px: String,
    #[serde(flatten)]
    attributes: BTreeMap<String, serde_json::Value>,
}
pub(crate) type Market = (Meta, Vec<Context>);

type Markets = BTreeMap<String, Market>;
pub(crate) fn market(dex: &str) -> Result<&'static Market, InfoError> {
    static MARKETS: LazyLock<Result<Markets, InfoError>> =
        LazyLock::new(|| parse(include_str!("../fixtures/markets.json")));
    MARKETS
        .as_ref()
        .map_err(|_| InfoError::Unavailable)?
        .get(dex)
        .ok_or(InfoError::Unavailable)
}
type DexMap = LazyLock<Result<BTreeMap<String, serde_json::Value>, InfoError>>;
pub(crate) static STATUS: DexMap = LazyLock::new(|| parse(include_str!("../fixtures/status.json")));
pub(crate) static LIMITS: DexMap = LazyLock::new(|| parse(include_str!("../fixtures/limits.json")));
pub(crate) static CAPS: DexMap =
    LazyLock::new(|| parse(include_str!("../fixtures/interestCaps.json")));
pub(crate) fn by_dex(data: &DexMap, dex: &str) -> Reply {
    Response::encode(
        data.as_ref()
            .map_err(|_| InfoError::Unavailable)?
            .get(dex)
            .ok_or(InfoError::Unavailable)?,
    )
}
pub(crate) fn asset(coin: &str) -> Result<&'static Context, InfoError> {
    let dex = coin.split_once(':').map_or("", |p| p.0);
    let (meta, ctx) = market(dex)?;
    meta.universe
        .iter()
        .zip(ctx)
        .find(|(a, _)| a.name == coin)
        .map(|(_, c)| c)
        .ok_or(InfoError::Unavailable)
}
pub(crate) fn mids(dex: &str) -> Reply {
    let Ok((meta, ctx)) = market(dex) else {
        return Ok(Response::fixed("null"));
    };
    let mut mids = BTreeMap::new();
    for (asset, data) in meta.universe.iter().zip(ctx) {
        if let Some(px) = &data.mid_px {
            mids.insert(&asset.name, px);
        }
    }
    if dex.is_empty() {
        let (spot, contexts) = super::spot::market()?;
        for pair in &spot.universe {
            let data = super::spot::context(pair, contexts)?;
            if let Some(px) = &data.mid_px {
                mids.insert(&pair.name, px);
            }
        }
    }
    Response::encode(&mids)
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rate {
    coin: String,
    funding_rate: String,
    premium: String,
    time: u64,
}
pub(crate) fn funding(coin: String, start: u64, end: Option<u64>) -> Reply {
    asset(&coin)?;
    let mut rows: Vec<Rate> = parse(include_str!("../fixtures/fundingHistory.json"))?;
    rows.retain(|r| r.time >= start && r.time <= end.unwrap_or(u64::MAX));
    rows.truncate(500);
    for row in &mut rows {
        row.coin.clone_from(&coin);
    }
    Response::encode(&rows)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Active<'a> {
    user: String,
    coin: &'a str,
    leverage: Leverage,
    max_trade_szs: [&'a str; 2],
    available_to_trade: [&'a str; 2],
    mark_px: &'a str,
}
#[derive(Serialize)]
struct Leverage {
    r#type: &'static str,
    value: u32,
}
pub(crate) fn active(user: [u8; 20], coin: &str) -> Reply {
    let ctx = asset(coin)?;
    Response::encode(&Active {
        user: ["0x", &hex::encode(user)].concat(),
        coin,
        leverage: Leverage {
            r#type: "cross",
            value: 20,
        },
        max_trade_szs: ["0.0"; 2],
        available_to_trade: ["0.0"; 2],
        mark_px: &ctx.mark_px,
    })
}
