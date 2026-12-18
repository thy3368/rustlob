use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use super::{InfoError, InfoResponseV3 as Response, Reply, parse, perpetuals, spot};
use crate::bootstrap::Internet::info_v3::wire::CandleRequest;

fn price(coin: &str) -> Result<Decimal, InfoError> {
    let ctx = perpetuals::asset(coin).or_else(|_| {
        let (meta, ctx) = spot::market()?;
        meta.universe
            .iter()
            .zip(ctx)
            .find(|(a, _)| a.name == coin)
            .map(|(_, c)| c)
            .ok_or(InfoError::Unavailable)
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
    let s = v.normalize().to_string();
    if s.contains('.') { s } else { format!("{s}.0") }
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
        let tick = mid / Decimal::from(10000);
        Book {
            coin,
            time: 1797599360575,
            spread: None,
            levels: [mid - tick, mid + tick].map(|px| {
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
            book.spread = Some(decimal(px(ask)? - px(bid)?));
        }
        for (side, levels) in book.levels.iter_mut().enumerate() {
            let mut grouped: Vec<Level> = Vec::with_capacity(20);
            for mut level in levels.drain(..) {
                let mut px: Decimal = level.px.parse().map_err(|_| InfoError::Unavailable)?;
                let ten = Decimal::TEN;
                let mut step = Decimal::new(1, u32::from(digits) - 1);
                if px <= Decimal::ZERO {
                    return Err(InfoError::Unavailable);
                }
                let mut scale = px;
                while scale >= ten {
                    step *= ten;
                    scale /= ten;
                }
                while scale < Decimal::ONE {
                    step /= ten;
                    scale *= ten;
                }
                step *= Decimal::from(mantissa.unwrap_or(1));
                px = if side == 0 {
                    (px / step).floor()
                } else {
                    (px / step).ceil()
                } * step;
                level.px = decimal(px);
                if let Some(last) = grouped.last_mut().filter(|l| l.px == level.px) {
                    let amount = |s: &str| s.parse::<Decimal>().map_err(|_| InfoError::Unavailable);
                    last.sz = decimal(amount(&last.sz)? + amount(&level.sz)?);
                    last.n += level.n;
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
            let minutes = match req.interval.as_str() {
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
            let step: u64 = minutes * 60000;
            let time = 1797465600000 / step * step;
            vec![Candle {
                t: time,
                close_time: time + step - 1,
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
