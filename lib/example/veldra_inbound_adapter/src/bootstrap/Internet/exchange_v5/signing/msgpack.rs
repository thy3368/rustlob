use super::{ExchangeActionV5, ExchangeV5Error};
pub(crate) fn encode(action: &ExchangeActionV5) -> Result<Vec<u8>, ExchangeV5Error> {
    rmp_serde::to_vec_named(action).map_err(|_| ExchangeV5Error::InvalidPayload)
}
