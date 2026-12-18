use std::collections::BTreeMap;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use serde_json::value::RawValue;

use super::account::*;
use super::compression::{self, DecodeError};
use super::market::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerEvent {
    SubscriptionResponse(SubscriptionResponse),
    Data(Box<ChannelData>),
    Post(PostResponse),
    Pong,
    Error(ProtocolError),
    Unknown {
        channel: String,
        raw: String,
    },
    MalformedBinary {
        bytes: Vec<u8>,
        reason: String,
    },
    Malformed {
        channel: Option<String>,
        raw: String,
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChannelData {
    Notification(Notification),
    WebData3(WebData3),
    TwapStates(TwapStates),
    ClearinghouseState(ClearinghouseState),
    OpenOrders(OpenOrders),
    Candle(Vec<Candle>),
    L2Book(Book),
    Trades(Vec<Trade>),
    OrderUpdates(Vec<OrderUpdate>),
    User(UserEvent),
    UserFills(UserFills),
    UserFundings(UserFundings),
    UserNonFundingLedgerUpdates(UserNonFundingLedgerUpdates),
    ActiveAssetCtx(ActiveAssetCtx),
    ActiveAssetData(ActiveAssetData),
    UserTwapSliceFills(UserTwapSliceFills),
    UserTwapHistory(UserTwapHistory),
    Bbo(Bbo),
    SpotState(SpotState),
    AllDexsClearinghouseState(AllDexsClearinghouseState),
    OutcomeMetaUpdates(Vec<OutcomeMetaUpdate>),
    FastAssetCtxs(CoinCtxUpdates),
    L2(L2),
    Pac(DexCtxUpdates),
    Sac(CoinCtxUpdates),
    AllMids(AllMids),
    AllDexsAssetCtxs(AllDexsAssetCtxs),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SubscriptionMethod {
    Subscribe,
    Unsubscribe,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SubscriptionResponse {
    pub method: SubscriptionMethod,
    pub subscription: AcknowledgedSubscription,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// 保留服务端确认中的默认值和新字段，也能确认原始订阅。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AcknowledgedSubscription {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(flatten)]
    pub fields: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum ProtocolError {
    Message(String),
    Object(BTreeMap<String, Value>),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "lowercase")]
pub enum PostPayload {
    Info(Value),
    Action(Value),
    Error(ProtocolError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostResponse {
    pub id: u64,
    pub response: PostPayload,
    pub headers: Option<Value>,
}

#[derive(Deserialize)]
struct Envelope<'a> {
    channel: &'a str,
    #[serde(borrow, default, deserialize_with = "present_raw")]
    data: Option<&'a RawValue>,
    #[serde(borrow)]
    headers: Option<&'a RawValue>,
}

fn present_raw<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<&'de RawValue>, D::Error> {
    <&RawValue>::deserialize(deserializer).map(Some)
}

/// 解析一条应用帧。未知通道和解码失败的已知帧均保留原始文本。
pub fn parse_text(text: &str) -> ServerEvent {
    let envelope = match serde_json::from_str::<Envelope<'_>>(text) {
        Ok(envelope) => envelope,
        Err(error) => return malformed(None, text, error.to_string()),
    };
    let Envelope {
        channel,
        data,
        headers,
    } = envelope;
    match parse_known(channel, data, headers) {
        Ok(Some(event)) => event,
        Ok(None) => ServerEvent::Unknown {
            channel: channel.to_owned(),
            raw: text.to_owned(),
        },
        Err(error) => malformed(Some(channel), text, error.to_string()),
    }
}

fn malformed(channel: Option<&str>, raw: &str, reason: String) -> ServerEvent {
    ServerEvent::Malformed {
        channel: channel.map(str::to_owned),
        raw: raw.to_owned(),
        reason,
    }
}

fn parse_known(
    channel: &str,
    data: Option<&RawValue>,
    headers: Option<&RawValue>,
) -> Result<Option<ServerEvent>, DecodeError> {
    let typed = match channel {
        "subscriptionResponse" => {
            return Ok(Some(ServerEvent::SubscriptionResponse(payload(data)?)));
        }
        "post" => return Ok(Some(ServerEvent::Post(post(data, headers)?))),
        "pong" => return Ok(Some(ServerEvent::Pong)),
        "error" => return Ok(Some(ServerEvent::Error(payload(data)?))),
        "notification" => ChannelData::Notification(payload(data)?),
        "webData3" => ChannelData::WebData3(payload(data)?),
        "twapStates" => ChannelData::TwapStates(payload(data)?),
        "clearinghouseState" => ChannelData::ClearinghouseState(payload(data)?),
        "openOrders" => ChannelData::OpenOrders(payload(data)?),
        "candle" => ChannelData::Candle(candles(data)?),
        "l2Book" => ChannelData::L2Book(payload(data)?),
        "trades" => ChannelData::Trades(payload(data)?),
        "orderUpdates" => ChannelData::OrderUpdates(payload(data)?),
        "user" => ChannelData::User(payload(data)?),
        "userFills" => ChannelData::UserFills(payload(data)?),
        "userFundings" => ChannelData::UserFundings(payload(data)?),
        "userNonFundingLedgerUpdates" => ChannelData::UserNonFundingLedgerUpdates(payload(data)?),
        "activeAssetCtx" => ChannelData::ActiveAssetCtx(payload(data)?),
        "activeAssetData" => ChannelData::ActiveAssetData(payload(data)?),
        "userTwapSliceFills" => ChannelData::UserTwapSliceFills(payload(data)?),
        "userTwapHistory" => ChannelData::UserTwapHistory(payload(data)?),
        "bbo" => ChannelData::Bbo(payload(data)?),
        "spotState" => ChannelData::SpotState(payload(data)?),
        "allDexsClearinghouseState" => ChannelData::AllDexsClearinghouseState(payload(data)?),
        "outcomeMetaUpdates" => ChannelData::OutcomeMetaUpdates(payload(data)?),
        "fastAssetCtxs" => ChannelData::FastAssetCtxs(compressed(data)?),
        "l2" => ChannelData::L2(l2(data)?),
        "pac" => ChannelData::Pac(compressed(data)?),
        "sac" => ChannelData::Sac(compressed(data)?),
        "allMids" => ChannelData::AllMids(payload(data)?),
        "allDexsAssetCtxs" => ChannelData::AllDexsAssetCtxs(payload(data)?),
        _ => return Ok(None),
    };
    Ok(Some(ServerEvent::Data(Box::new(typed))))
}

fn payload<T: DeserializeOwned>(data: Option<&RawValue>) -> Result<T, DecodeError> {
    Ok(serde_json::from_str(
        data.ok_or(DecodeError::MissingData)?.get(),
    )?)
}

fn compressed<T: DeserializeOwned>(data: Option<&RawValue>) -> Result<T, DecodeError> {
    let encoded: String = payload(data)?;
    compression::decode(&encoded)
}

fn candles(data: Option<&RawValue>) -> Result<Vec<Candle>, DecodeError> {
    let raw = data.ok_or(DecodeError::MissingData)?;
    if raw.get().starts_with('{') {
        Ok(vec![payload(Some(raw))?])
    } else {
        payload(Some(raw))
    }
}

fn l2(data: Option<&RawValue>) -> Result<L2, DecodeError> {
    #[derive(Deserialize)]
    struct L2Envelope {
        s: Option<Book>,
        u: Option<BookDelta>,
        c: Option<String>,
    }
    let L2Envelope { s, u, c } = payload(data)?;
    match (s, u, c) {
        (Some(snapshot), None, None) => Ok(L2::Snapshot(snapshot)),
        (None, Some(diff), None) => Ok(L2::Increment(diff)),
        (None, None, Some(encoded)) => Ok(L2::Increment(compression::decode(&encoded)?)),
        _ => Err(DecodeError::Invalid("l2 payload")),
    }
}

fn post(data: Option<&RawValue>, headers: Option<&RawValue>) -> Result<PostResponse, DecodeError> {
    #[derive(Deserialize)]
    struct WirePost {
        id: u64,
        response: Box<RawValue>,
        headers: Option<Value>,
    }
    #[derive(Deserialize)]
    struct ResponseHeaders {
        headers: Option<Value>,
    }
    let WirePost {
        id,
        response,
        headers: data_headers,
    } = payload(data)?;
    let response_headers: ResponseHeaders = payload(Some(&response))?;
    Ok(PostResponse {
        id,
        response: payload(Some(&response))?,
        headers: data_headers.or(response_headers.headers).or(headers
            .map(|raw| serde_json::from_str(raw.get()))
            .transpose()?),
    })
}
