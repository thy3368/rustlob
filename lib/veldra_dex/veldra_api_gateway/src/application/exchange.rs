pub mod result {
    pub use veldra_exchange_protocol::{ExchangeResult, *};
}
pub use veldra_exchange_protocol::*;

pub struct SigningContext {
    pub signer: Address,
    pub cosigners: Vec<Address>,
}
pub type ExchangeError = &'static str;
pub trait ExchangeExecutor: Send + Sync {
    fn network(&self) -> Network;
    fn execute(
        &self,
        action: ExchangeAction,
        signing: SigningContext,
        nonce: Nonce,
        vault: Option<Address>,
    ) -> Result<ExchangeResult, ExchangeError>;
}
