use std::sync::LazyLock;

use super::perpetuals::Market;
use super::{InfoError, parse};
pub(crate) fn market() -> Result<&'static Market, InfoError> {
    static SPOT: LazyLock<Result<Market, InfoError>> =
        LazyLock::new(|| parse(include_str!("../fixtures/spotMetaAndAssetCtxs.json")));
    SPOT.as_ref().map_err(|_| InfoError::Unavailable)
}
