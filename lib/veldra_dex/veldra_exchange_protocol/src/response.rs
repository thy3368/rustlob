use super::*;
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "camelCase")]
pub enum ExchangeResult {
    Default,
    Order(OrderResponse),
    Cancel(CancelResponse),
    TwapOrder(TwapOrderResponse),
    TwapCancel(TwapCancelResponse),
    TrailingStop(TrailingStopResponse),
    CreateSubAccount(Address),
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OrderResponse {
    pub statuses: Vec<OrderStatus>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CancelResponse {
    pub statuses: Vec<CancelStatus>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TwapOrderResponse {
    pub status: TwapOrderStatus,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TwapCancelResponse {
    pub status: CancelStatus,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrailingStopResponse {
    pub oid: OrderId,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TwapOrderStatus {
    Running {
        #[serde(rename = "twapId")]
        twap_id: TwapId,
    },
    Error(String),
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CancelStatus {
    Success,
    Error(String),
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OrderStatus {
    Resting(RestingOrder),
    Filled(FilledOrder),
    WaitingForTrigger,
    WaitingForFill,
    Error(String),
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestingOrder {
    pub oid: OrderId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cloid: Option<Cloid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_sz: Option<Size>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_px: Option<Price>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilledOrder {
    pub oid: OrderId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cloid: Option<Cloid>,
    pub total_sz: Size,
    pub avg_px: Price,
}
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", content = "response", rename_all = "lowercase")]
pub enum ExchangeResponse {
    Ok(ExchangeResult),
    Err(String),
}

pub type ExchangeSuccess = ExchangeResult;
