use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer};
use serde_json::Value;

/// 增量字段有三种状态。只有 Null 会清除已有值。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum FieldUpdate<T> {
    #[default]
    Missing,
    Null,
    Value(T),
}
impl<'de, T: Deserialize<'de>> Deserialize<'de> for FieldUpdate<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(match Option::<T>::deserialize(d)? {
            None => Self::Null,
            Some(value) => Self::Value(value),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetCtxUpdate {
    #[serde(default)]
    pub mark_px: FieldUpdate<String>,
    #[serde(default)]
    pub mid_px: FieldUpdate<String>,
    #[serde(default)]
    pub prev_day_px: FieldUpdate<String>,
    #[serde(default)]
    pub day_ntl_vlm: FieldUpdate<String>,
    #[serde(default)]
    pub day_base_vlm: FieldUpdate<String>,
    #[serde(default)]
    pub funding: FieldUpdate<String>,
    #[serde(default)]
    pub open_interest: FieldUpdate<String>,
    #[serde(default)]
    pub oracle_px: FieldUpdate<String>,
    #[serde(default)]
    pub premium: FieldUpdate<String>,
    #[serde(default)]
    pub impact_pxs: FieldUpdate<[String; 2]>,
    #[serde(default)]
    pub circulating_supply: FieldUpdate<String>,
    #[serde(default)]
    pub total_supply: FieldUpdate<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

pub type CoinCtxUpdates = BTreeMap<String, AssetCtxUpdate>;
/// DEX 与资产均按 wire 顺序排列，空对象占据原资产索引。
pub type DexCtxUpdates = Vec<(String, Vec<AssetCtxUpdate>)>;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct BookLevel {
    pub px: String,
    pub sz: String,
    pub n: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Book {
    pub coin: String,
    pub time: u64,
    pub levels: [Vec<BookLevel>; 2],
}
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Bbo {
    pub coin: String,
    pub time: u64,
    pub bbo: [Option<BookLevel>; 2],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum L2 {
    Snapshot(Book),
    Increment(BookDelta),
}
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct BookDelta {
    #[serde(rename = "c")]
    pub coin: String,
    #[serde(rename = "t")]
    pub time: u64,
    #[serde(rename = "l")]
    pub levels: [Vec<LevelUpdate>; 2],
    /// 上一份盘口的档位索引。应用新增或替换档位前先处理删除。
    #[serde(rename = "r")]
    pub removed: [Vec<usize>; 2],
}
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LevelUpdate {
    #[serde(rename = "p")]
    pub px: String,
    #[serde(rename = "s")]
    pub sz: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AllMids {
    pub mids: BTreeMap<String, String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AllDexsAssetCtxs {
    pub ctxs: DexCtxUpdates,
}
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ActiveAssetCtx {
    pub coin: String,
    pub ctx: AssetCtxUpdate,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Trade {
    pub coin: String,
    pub side: String,
    pub px: String,
    pub sz: String,
    pub time: u64,
    pub hash: String,
    pub tid: u64,
    pub users: [String; 2],
}
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Candle {
    #[serde(rename = "t")]
    pub open_time: u64,
    #[serde(rename = "T")]
    pub close_time: u64,
    #[serde(rename = "s")]
    pub coin: String,
    #[serde(rename = "i")]
    pub interval: String,
    #[serde(rename = "o")]
    pub open: String,
    #[serde(rename = "c")]
    pub close: String,
    #[serde(rename = "h")]
    pub high: String,
    #[serde(rename = "l")]
    pub low: String,
    #[serde(rename = "v")]
    pub volume: String,
    #[serde(rename = "n")]
    pub trades: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OutcomeMetaUpdate {
    OutcomeCreated(OutcomeSpec),
    OutcomeSettled(u64),
    QuestionUpdated(QuestionSpec),
    QuestionSettled(u64),
}
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutcomeSpec {
    pub outcome: u64,
    pub name: String,
    pub description: String,
    pub side_specs: [OutcomeSideSpec; 2],
}
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct OutcomeSideSpec {
    pub name: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionSpec {
    pub question: u64,
    pub name: String,
    pub description: String,
    pub fallback_outcome: u64,
    pub named_outcomes: Vec<u64>,
    pub settled_named_outcomes: Vec<u64>,
}
