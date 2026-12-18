use std::sync::LazyLock;

use super::perpetuals::Market;
use super::{InfoError, parse};
pub(crate) fn market() -> Result<&'static Market, InfoError> {
    static SPOT: LazyLock<Result<Market, InfoError>> =
        LazyLock::new(|| parse(include_str!("../fixtures/spotMetaAndAssetCtxs.json")));
    SPOT.as_ref().map_err(|_| InfoError::Unavailable)
}

use super::perpetuals::{Asset, Context};

// 主网 universe 跳过已移除的交易对，上下文仍保留其槽位。
pub(crate) fn context<'a>(pair: &Asset, contexts: &'a [Context]) -> Result<&'a Context, InfoError> {
    pair.index
        .and_then(|index| contexts.get(index))
        .ok_or(InfoError::Unavailable)
}
