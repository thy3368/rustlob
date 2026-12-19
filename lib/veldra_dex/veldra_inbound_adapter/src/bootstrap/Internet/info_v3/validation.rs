use super::{InfoError, InfoRequestV3};

impl InfoRequestV3 {
    pub fn validate(&self) -> Result<(), InfoError> {
        match self {
            Self::L2Book {
                n_sig_figs,
                mantissa,
                ..
            } => match (n_sig_figs, mantissa) {
                (None | Some(2..=5), None) | (Some(5), Some(1 | 2 | 5)) => Ok(()),
                _ => Err(InfoError::Unavailable),
            },
            Self::CandleSnapshot { req }
                if !matches!(
                    req.interval.as_str(),
                    "1m" | "3m"
                        | "5m"
                        | "15m"
                        | "30m"
                        | "1h"
                        | "2h"
                        | "4h"
                        | "8h"
                        | "12h"
                        | "1d"
                        | "3d"
                        | "1w"
                        | "1M"
                ) =>
            {
                Err(InfoError::Invalid)
            }
            // 2026-12-18 双网实测均为 422，SDK 仍包含此方法。
            Self::UserDexAbstraction(_) => Err(InfoError::Invalid),
            _ => Ok(()),
        }
    }
}
