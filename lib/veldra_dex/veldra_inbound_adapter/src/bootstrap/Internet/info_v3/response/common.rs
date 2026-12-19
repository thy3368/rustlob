use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use super::{InfoError, InfoResponseV3 as Response, Reply, parse, perpetuals, spot};
use crate::bootstrap::Internet::info_v3::wire::CandleRequest;

fn price(coin: &str) -> Result<Decimal, InfoError> {
    let ctx = perpetuals::asset(coin).or_else(|_| {
        let (meta, ctx) = spot::market()?;
        let pair = meta
            .universe
            .iter()
            .find(|a| a.name == coin)
            .ok_or(InfoError::Unavailable)?;
        spot::context(pair, ctx)
    })?;
    ctx.mark_px.parse().map_err(|_| InfoError::Unavailable)
}

#[derive(Deserialize, Serialize)]
struct Level {
    px: String,
    sz: String,
    n: u64,
}
#[derive(Deserialize, Serialize)]
struct Book {
    coin: String,
    time: u64,
    levels: [Vec<Level>; 2],
    #[serde(skip_serializing_if = "Option::is_none")]
    spread: Option<String>,
}

fn decimal(v: Decimal) -> String {
    let mut s = v.normalize().to_string();
    if !s.contains('.') {
        s.push_str(".0");
    }
    s
}
pub(crate) fn book(coin: String, sig: Option<u8>, mantissa: Option<u8>) -> Reply {
    let mid = price(&coin)?;
    let raw = match coin.as_str() {
        "BTC" => include_str!("../fixtures/l2Book.json"),
        "@1" => include_str!("../fixtures/book6.json"),
        "xyz:XYZ100" => include_str!("../fixtures/book7.json"),
        _ => "",
    };
    let mut book = if raw.is_empty() {
        let tick = mid
            .checked_div(Decimal::from(10000))
            .ok_or(InfoError::Unavailable)?;
        Book {
            coin,
            time: 1797599360575,
            spread: None,
            levels: [
                mid.checked_sub(tick).ok_or(InfoError::Unavailable)?,
                mid.checked_add(tick).ok_or(InfoError::Unavailable)?,
            ]
            .map(|px| {
                vec![Level {
                    px: decimal(px),
                    sz: "1.0".into(),
                    n: 1,
                }]
            }),
        }
    } else {
        parse(raw)?
    };
    if let Some(digits) = sig {
        if let (Some(bid), Some(ask)) = (book.levels[0].first(), book.levels[1].first()) {
            let px = |l: &Level| l.px.parse::<Decimal>().map_err(|_| InfoError::Unavailable);
            book.spread = Some(decimal(
                px(ask)?
                    .checked_sub(px(bid)?)
                    .ok_or(InfoError::Unavailable)?,
            ));
        }
        for (side, levels) in book.levels.iter_mut().enumerate() {
            let mut grouped: Vec<Level> = Vec::with_capacity(20);
            for mut level in levels.drain(..) {
                let mut px: Decimal = level.px.parse().map_err(|_| InfoError::Unavailable)?;
                let step = price_step(px, digits, mantissa)?;
                let units = px.checked_div(step).ok_or(InfoError::Unavailable)?;
                px = if side == 0 {
                    units.floor()
                } else {
                    units.ceil()
                }
                .checked_mul(step)
                .ok_or(InfoError::Unavailable)?;
                level.px = decimal(px);
                if let Some(last) = grouped.last_mut().filter(|l| l.px == level.px) {
                    let amount = |s: &str| s.parse::<Decimal>().map_err(|_| InfoError::Unavailable);
                    last.sz = decimal(
                        amount(&last.sz)?
                            .checked_add(amount(&level.sz)?)
                            .ok_or(InfoError::Unavailable)?,
                    );
                    last.n = last.n.checked_add(level.n).ok_or(InfoError::Unavailable)?;
                } else {
                    grouped.push(level);
                }
            }
            *levels = grouped;
        }
    }
    Response::encode(&book)
}

#[derive(Deserialize, Serialize)]
struct Candle {
    t: u64,
    #[serde(rename = "T")]
    close_time: u64,
    s: String,
    i: String,
    o: String,
    c: String,
    h: String,
    l: String,
    v: String,
    n: u64,
}
pub(crate) fn candles(req: CandleRequest) -> Reply {
    let px = decimal(price(&req.coin)?);
    let mut rows: Vec<Candle> = match (req.coin.as_str(), req.interval.as_str()) {
        ("BTC", "15m") => parse(include_str!("../fixtures/candleSnapshot.json"))?,
        ("BTC", "1d") => parse(include_str!("../fixtures/noEnd.json"))?,
        _ => {
            let minutes: u64 = match req.interval.as_str() {
                "1m" => 1,
                "3m" => 3,
                "5m" => 5,
                "15m" => 15,
                "30m" => 30,
                "1h" => 60,
                "2h" => 120,
                "4h" => 240,
                "8h" => 480,
                "12h" => 720,
                "1d" => 1440,
                "3d" => 4320,
                "1w" => 10080,
                "1M" => 43200,
                _ => return Err(InfoError::Invalid),
            };
            let step: u64 = minutes.checked_mul(60000).ok_or(InfoError::Unavailable)?;
            let time = 1797465600000u64
                .checked_div(step)
                .and_then(|v| v.checked_mul(step))
                .ok_or(InfoError::Unavailable)?;
            vec![Candle {
                t: time,
                close_time: time
                    .checked_add(step)
                    .and_then(|t| t.checked_sub(1))
                    .ok_or(InfoError::Unavailable)?,
                s: req.coin,
                i: req.interval,
                o: px.clone(),
                c: px.clone(),
                l: px.clone(),
                h: px,
                v: "1.0".into(),
                n: 1,
            }]
        }
    };
    rows.retain(|r| r.close_time >= req.start_time && r.t <= req.end_time.unwrap_or(u64::MAX));
    rows.truncate(5000);
    Response::encode(&rows)
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Fill {
    coin: String,
    px: String,
    sz: String,
    side: String,
    time: u64,
    start_position: String,
    dir: String,
    closed_pnl: String,
    hash: String,
    oid: u64,
    crossed: bool,
    fee: String,
    tid: u64,
    fee_token: String,
    twap_id: Option<u64>,
}
pub(crate) fn fills(
    user: [u8; 20],
    range: Option<std::ops::RangeInclusive<u64>>,
    aggregate: bool,
) -> Reply {
    let mut rows: Vec<Fill> = if user == [0; 20] {
        parse(include_str!("../fixtures/settlement.json"))?
    } else if user[19] == 1 && user[..19] == [0; 19] {
        parse(include_str!("../fixtures/userFills.json"))?
    } else {
        return Ok(Response::fixed("[]"));
    };
    if let Some(bounds) = range {
        rows.retain(|r| bounds.contains(&r.time));
        rows.reverse();
    }
    if aggregate {
        rows = aggregate_fills(rows)?;
    }
    rows.truncate(2000);
    Response::encode(&rows)
}

fn price_step(px: Decimal, digits: u8, mantissa: Option<u8>) -> Result<Decimal, InfoError> {
    let ten = Decimal::TEN;
    let mut step = Decimal::new(
        1,
        u32::from(digits)
            .checked_sub(1)
            .ok_or(InfoError::Unavailable)?,
    );
    if px <= Decimal::ZERO {
        return Err(InfoError::Unavailable);
    }
    let mut scale = px;
    while scale >= ten {
        step = step.checked_mul(ten).ok_or(InfoError::Unavailable)?;
        scale = scale.checked_div(ten).ok_or(InfoError::Unavailable)?;
    }
    while scale < Decimal::ONE {
        step = step.checked_div(ten).ok_or(InfoError::Unavailable)?;
        scale = scale.checked_mul(ten).ok_or(InfoError::Unavailable)?;
    }
    step = step
        .checked_mul(Decimal::from(mantissa.unwrap_or(1)))
        .ok_or(InfoError::Unavailable)?;
    Ok(step)
}

fn aggregate_fills(rows: Vec<Fill>) -> Result<Vec<Fill>, InfoError> {
    let mut merged: Vec<Fill> = Vec::with_capacity(rows.len());
    for fill in rows {
        if let Some(last) = merged
            .last_mut()
            .filter(|r| r.oid == fill.oid && r.time == fill.time && r.px == fill.px)
        {
            let add = |a: &str, b: &str| -> Result<String, InfoError> {
                let amount = |s: &str| s.parse::<Decimal>().map_err(|_| InfoError::Unavailable);
                Ok(decimal(
                    amount(a)?
                        .checked_add(amount(b)?)
                        .ok_or(InfoError::Unavailable)?,
                ))
            };
            last.sz = add(&last.sz, &fill.sz)?;
            last.fee = add(&last.fee, &fill.fee)?;
            last.closed_pnl = add(&last.closed_pnl, &fill.closed_pnl)?;
        } else {
            merged.push(fill);
        }
    }
    Ok(merged)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn significant_digit_boundaries() -> Result<(), InfoError> {
        for (px, step) in [
            (Decimal::ONE, Decimal::new(1, 2)),
            (Decimal::new(999, 3), Decimal::new(1, 3)),
            (Decimal::new(1, 1), Decimal::new(1, 3)),
            (Decimal::TEN, Decimal::new(1, 1)),
        ] {
            assert_eq!(price_step(px, 3, None)?, step);
        }
        assert_eq!(
            price_step(Decimal::ZERO, 2, None),
            Err(InfoError::Unavailable)
        );
        Ok(())
    }

    #[test]
    fn same_price_and_timestamp_required_for_combining_partial_fills() -> Result<(), InfoError> {
        let row = || -> Result<Fill, InfoError> {
            let mut rows: Vec<Fill> = parse(include_str!("../fixtures/userFills.json"))?;
            rows.pop().ok_or(InfoError::Unavailable)
        };
        let mut next_time = row()?;
        next_time.time = next_time.time.saturating_add(1);
        let mut next_price = row()?;
        next_price.px = "1338.5".into();
        let mut result = aggregate_fills(vec![row()?, row()?, next_time, row()?, next_price])?;
        assert_eq!(result.len(), 4);
        assert_eq!(
            result.first_mut().ok_or(InfoError::Unavailable)?.sz,
            "0.000000004"
        );
        Ok(())
    }
}
