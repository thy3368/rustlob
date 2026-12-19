use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExchangeResponseWire {
    pub status: &'static str,
    pub response: ExchangeResponsePayloadWire,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type")]
pub enum ExchangeResponsePayloadWire {
    #[serde(rename = "default")]
    Default,
    #[serde(rename = "order")]
    Order { data: OrderResponseDataWire },
    #[serde(rename = "cancel")]
    Cancel { data: CancelResponseDataWire },
    #[serde(rename = "twapCancel")]
    TwapCancel { data: TwapCancelResponseDataWire },
    #[serde(rename = "twapOrder")]
    TwapOrder { data: TwapOrderResponseDataWire },
}

pub type OrderResponseDataWire = ExchangeStatusesDataWire<OrderStatusWire>;
pub type CancelResponseDataWire = ExchangeStatusesDataWire<CancelStatusWire>;
pub type TwapCancelResponseDataWire = ExchangeStatusDataWire<TwapCancelStatusWire>;
pub type TwapOrderResponseDataWire = ExchangeStatusDataWire<TwapOrderStatusWire>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExchangeStatusesDataWire<TStatus> {
    pub statuses: Vec<TStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExchangeStatusDataWire<TStatus> {
    pub status: TStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum OrderStatusWire {
    Resting { resting: RestingOrderStatusWire },
    Filled { filled: FilledOrderStatusWire },
    Error { error: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RestingOrderStatusWire {
    pub oid: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FilledOrderStatusWire {
    #[serde(rename = "totalSz")]
    pub total_sz: String,
    #[serde(rename = "avgPx")]
    pub avg_px: String,
    pub oid: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum CancelStatusWire {
    Success(&'static str),
    Error { error: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum TwapCancelStatusWire {
    Success(&'static str),
    Error { error: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum TwapOrderStatusWire {
    Running { running: RunningTwapStatusWire },
    Error { error: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RunningTwapStatusWire {
    #[serde(rename = "twapId")]
    pub twap_id: u64,
}

impl Default for ExchangeResponseWire {
    fn default() -> Self {
        Self::new(ExchangeResponsePayloadWire::Default)
    }
}
impl ExchangeResponseWire {
    pub fn order(statuses: Vec<OrderStatusWire>) -> Self {
        Self::new(ExchangeResponsePayloadWire::Order {
            data: ExchangeStatusesDataWire { statuses },
        })
    }

    pub fn cancel(statuses: Vec<CancelStatusWire>) -> Self {
        Self::new(ExchangeResponsePayloadWire::Cancel {
            data: ExchangeStatusesDataWire { statuses },
        })
    }

    pub fn twap_cancel(status: TwapCancelStatusWire) -> Self {
        Self::new(ExchangeResponsePayloadWire::TwapCancel {
            data: ExchangeStatusDataWire { status },
        })
    }

    pub fn twap_order(status: TwapOrderStatusWire) -> Self {
        Self::new(ExchangeResponsePayloadWire::TwapOrder {
            data: ExchangeStatusDataWire { status },
        })
    }

    fn new(response: ExchangeResponsePayloadWire) -> Self {
        Self {
            status: "ok",
            response,
        }
    }
}
