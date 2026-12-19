use serde::{Deserialize, Serialize};

use crate::Network;
mod account;
mod action;
mod common;
mod deploy;
pub mod result;
mod trading;
pub use account::*;
pub use action::*;
pub use common::*;
pub use deploy::*;
pub use result::*;
pub use trading::*;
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
