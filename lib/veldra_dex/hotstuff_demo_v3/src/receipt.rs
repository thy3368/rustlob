use SubmitError::InvalidReceipt;
use bumpalo::collections::Vec as ArenaVec;
use common_entity::{Bump, CreatedEntityEvent, ReplayableDomainEventV7, UpdatedEntityEvents};
use example_core_use_case::CancelSpotOrderFsmV3Changes;
use example_core_use_case::pipe::freeze_spot_order::FreezeSpotOrderPipeChanges;
use example_core_use_case::pipe::line::place_spot_order_pipeline_v2::PlaceSpotOrderPipelineV2Changes;
use example_core_use_case::pipe::match_spot_order::MatchSpotOrderPipeChanges;
use example_core_use_case::pipe::place_spot_order::PlaceSpotOrderPipeChanges;
use example_core_use_case::pipe::settle_matched_spot_trades::SettleTradesPipeChanges;
use example_core_use_case::pipe::unfreeze_matched_spot_orders::UnfreezeMatchedSpotOrdersPipeChanges;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::value::RawValue;

use super::{CommandResult, CommittedReceipt};

#[derive(Debug)]
pub enum SubmitError {
    InvalidId,
    Duplicate,
    Unavailable,
    InvalidReceipt,
}

/// 跨线程传递的已提交回执，保留原始 JSON 供 HTTP 直接返回。
#[derive(Debug, PartialEq, Eq)]
pub struct CommittedExecution {
    pub request_id: String,
    pub height: u64,
    receipt_bytes: Vec<u8>,
}

// 提交线程只检查信封，延迟到消费端再为成功结果分配事件。
#[derive(Deserialize)]
enum Outcome<'a> {
    Place(#[serde(borrow)] Result<&'a RawValue, &'a RawValue>),
    Cancel(#[serde(borrow)] Result<&'a RawValue, &'a RawValue>),
}

impl CommittedExecution {
    pub fn from_bytes(id: &str, receipt_bytes: Vec<u8>) -> Result<Self, SubmitError> {
        let receipt: CommittedReceipt<Outcome<'_>> = decode(&receipt_bytes)?;
        if receipt.request_id != id {
            return Err(InvalidReceipt);
        }
        Ok(Self {
            request_id: receipt.request_id,
            height: receipt.height,
            receipt_bytes,
        })
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.receipt_bytes
    }

    /// 返回值只依赖接收端 arena，解码后可立即释放回执。
    pub fn result<'a>(&self, arena: &'a Bump) -> Result<CommandResult<'a>, SubmitError> {
        #[derive(Deserialize)]
        struct Body<'b> {
            #[serde(borrow)]
            result: Outcome<'b>,
        }
        let body: Body<'_> = decode(&self.receipt_bytes)?;
        Ok(match body.result {
            Outcome::Place(r) => CommandResult::Place(restore_result(r, arena)?),
            Outcome::Cancel(r) => CommandResult::Cancel(restore_result(r, arena)?),
        })
    }
}

fn restore_result<'a, T: Restore<'a>, E: DeserializeOwned>(
    result: Result<&RawValue, &RawValue>,
    arena: &'a Bump,
) -> Result<Result<T, E>, SubmitError> {
    match result {
        Ok(raw) => Ok(Ok(T::restore(raw, arena)?)),
        Err(raw) => Ok(Err(parse(raw)?)),
    }
}

fn decode<'de, T: Deserialize<'de>>(bytes: &'de [u8]) -> Result<T, SubmitError> {
    let mut reader = serde_json::Deserializer::from_slice(bytes);
    let result = T::deserialize(&mut reader).map_err(|_| InvalidReceipt)?;
    reader.end().map_err(|_| InvalidReceipt)?;
    Ok(result)
}

fn parse<'de, T: Deserialize<'de>>(raw: &'de RawValue) -> Result<T, SubmitError> {
    decode(raw.get().as_bytes())
}

trait Restore<'a>: Sized {
    fn restore(raw: &RawValue, arena: &'a Bump) -> Result<Self, SubmitError>;
}

#[derive(Deserialize)]
struct Snapshot<E> {
    after: E,
    events: Vec<Archive>,
}

#[derive(Deserialize)]
struct Archive {
    encoded: Vec<u8>,
}

impl<'a, E: DeserializeOwned, const N: usize> Restore<'a> for CreatedEntityEvent<'a, E, N> {
    fn restore(raw: &RawValue, arena: &'a Bump) -> Result<Self, SubmitError> {
        let Snapshot { after, events } = parse(raw)?;
        if events.len() != N {
            return Err(InvalidReceipt);
        }
        let events = events
            .into_iter()
            .map(|e| {
                ReplayableDomainEventV7::decode_in(arena, &e.encoded).map_err(|_| InvalidReceipt)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self::new(
            after,
            events.try_into().map_err(|_| InvalidReceipt)?,
        ))
    }
}

impl<'a, E: DeserializeOwned> Restore<'a> for UpdatedEntityEvents<'a, E> {
    fn restore(raw: &RawValue, arena: &'a Bump) -> Result<Self, SubmitError> {
        let Snapshot { after, events } = parse(raw)?;
        match events.as_slice() {
            [] => Ok(Self::empty(after)),
            [e] => Ok(Self::new(
                after,
                [ReplayableDomainEventV7::decode_in(arena, &e.encoded)
                    .map_err(|_| InvalidReceipt)?],
            )),
            _ => Err(InvalidReceipt),
        }
    }
}

impl<'a, T: Restore<'a>> Restore<'a> for ArenaVec<'a, T> {
    fn restore(raw: &RawValue, arena: &'a Bump) -> Result<Self, SubmitError> {
        let items: Vec<&RawValue> = parse(raw)?;
        let mut output = Self::with_capacity_in(items.len(), arena);
        for item in items {
            output.push(T::restore(item, arena)?);
        }
        Ok(output)
    }
}

impl<'a, T: Restore<'a>> Restore<'a> for Option<T> {
    fn restore(raw: &RawValue, arena: &'a Bump) -> Result<Self, SubmitError> {
        parse::<Option<&RawValue>>(raw)?
            .map(|v| T::restore(v, arena))
            .transpose()
    }
}

// 只借用各字段的 JSON 片段，字段类型由原生 Changes 的构造器推断。
macro_rules! restore_struct {
    ($name:ident { $($field:ident),+ }) => {
        impl<'a> Restore<'a> for $name<'a> {
            fn restore(raw: &RawValue, arena: &'a Bump) -> Result<Self, SubmitError> {
                #[derive(Deserialize)]
                struct Fields<'b> { $(#[serde(borrow)] $field: &'b RawValue),+ }
                let fields: Fields<'_> = parse(raw)?;
                Ok(Self { $($field: Restore::restore(fields.$field, arena)?),+ })
            }
        }
    };
}

macro_rules! restore_enum {
    ($name:ident { $($branch:ident $( { $($field:ident),+ } )?),+ $(,)? }) => {
        impl<'a> Restore<'a> for $name<'a> {
            fn restore(raw: &RawValue, arena: &'a Bump) -> Result<Self, SubmitError> {
                #[derive(Deserialize)]
                enum Fields<'b> { $($branch $( { $(#[serde(borrow)] $field: &'b RawValue),+ } )?),+ }
                Ok(match parse(raw)? {
                    $(Fields::$branch $( { $($field),+ } )? => Self::$branch $( {
                        $($field: Restore::restore($field, arena)?),+
                    } )?),+
                })
            }
        }
    };
}

restore_struct!(CancelSpotOrderFsmV3Changes { order, balance });
restore_struct!(PlaceSpotOrderPipeChanges { order });
restore_struct!(FreezeSpotOrderPipeChanges { order, balance });
restore_struct!(SettleTradesPipeChanges {
    settled_trades,
    updated_balances
});
restore_struct!(UnfreezeMatchedSpotOrdersPipeChanges { updated_balances });
restore_enum!(MatchSpotOrderPipeChanges {
    Resting,
    Rejected { taker },
    PartiallyFilled { taker, makers, trades },
    Filled { taker, makers, trades },
    CanceledAfterPartialFill { taker, makers, trades },
});
restore_enum!(PlaceSpotOrderPipelineV2Changes {
    Resting { created_order, frozen },
    Rejected { created_order, frozen, matched, unfrozen },
    PartiallyFilled { created_order, frozen, matched, settled, unfrozen },
    Filled { created_order, frozen, matched, settled, unfrozen },
    CanceledAfterPartialFill { created_order, frozen, matched, settled, unfrozen },
});
