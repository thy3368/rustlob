use super::*;
/// 交易命令 Order。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct OrderAction {
    pub orders: Vec<OrderRequest>,
    pub grouping: OrderGrouping,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builder: Option<BuilderInfo>,
}
/// 交易命令 Cancel。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CancelAction {
    pub cancels: Vec<CancelRequest>,
}
/// 交易命令 CancelByCloid。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CancelByCloidAction {
    pub cancels: Vec<CancelByCloidRequest>,
}
/// 交易命令 Modify。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ModifyAction {
    pub oid: OrderReference,
    pub order: OrderRequest,
}
/// 交易命令 BatchModify。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct BatchModifyAction {
    pub modifies: Vec<ModifyAction>,
}
/// 交易命令 ScheduleCancel。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ScheduleCancelAction {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<TimestampMs>,
}
/// 交易命令 TwapOrder。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TwapOrderAction {
    pub twap: TwapRequest,
}
/// 交易命令 TwapCancel。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TwapCancelAction {
    #[serde(rename = "a")]
    pub asset: AssetId,
    #[serde(rename = "t")]
    pub twap_id: TwapId,
}
/// 交易命令 TrailingStop。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TrailingStopAction {
    pub asset: AssetId,
    pub is_buy: bool,
    pub sz: Size,
    pub reduce_only: bool,
    pub retracement: Retracement,
    pub activation_px: Option<Price>,
}
/// 嵌套参数 OrderRequest。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct OrderRequest {
    #[serde(rename = "a")]
    pub asset: AssetId,
    #[serde(rename = "b")]
    pub is_buy: bool,
    #[serde(rename = "p")]
    pub price: Price,
    #[serde(rename = "s")]
    pub size: Size,
    #[serde(rename = "r")]
    pub reduce_only: bool,
    #[serde(rename = "t")]
    pub order_type: OrderType,
    #[serde(rename = "c")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloid: Option<Cloid>,
}
/// 嵌套参数 LimitOrder。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct LimitOrder {
    pub tif: TimeInForce,
}
/// 嵌套参数 TriggerOrder。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TriggerOrder {
    pub is_market: bool,
    pub trigger_px: Price,
    pub tpsl: TpSl,
}
/// 嵌套参数 BuilderInfo。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct BuilderInfo {
    #[serde(rename = "b")]
    pub builder: Address,
    #[serde(rename = "f")]
    pub fee: u64,
}
/// 嵌套参数 CancelRequest。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CancelRequest {
    #[serde(rename = "a")]
    pub asset: AssetId,
    #[serde(rename = "o")]
    pub oid: OrderId,
}
/// 嵌套参数 CancelByCloidRequest。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CancelByCloidRequest {
    pub asset: AssetId,
    pub cloid: Cloid,
}
/// 嵌套参数 TwapRequest。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TwapRequest {
    #[serde(rename = "a")]
    pub asset: AssetId,
    #[serde(rename = "b")]
    pub is_buy: bool,
    #[serde(rename = "s")]
    pub size: Size,
    #[serde(rename = "r")]
    pub reduce_only: bool,
    #[serde(rename = "m")]
    pub minutes: u64,
    #[serde(rename = "t")]
    pub randomize: bool,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TimeInForce {
    Gtc,
    Ioc,
    Alo,
    FrontendMarket,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OrderGrouping {
    #[serde(rename = "na")]
    Na,
    #[serde(rename = "normalTpsl")]
    NormalTpsl,
    #[serde(rename = "positionTpsl")]
    PositionTpsl,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TpSl {
    #[serde(rename = "tp")]
    Tp,
    #[serde(rename = "sl")]
    Sl,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OrderType {
    Limit(LimitOrder),
    Trigger(TriggerOrder),
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Retracement {
    Pct(String),
    Px(Price),
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum OrderReference {
    Oid(OrderId),
    Cloid(Cloid),
}
