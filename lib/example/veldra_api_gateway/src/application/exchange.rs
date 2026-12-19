use serde::{Deserialize, Serialize};

use crate::Network;
mod account;
mod command;
mod common;
mod deploy;
pub mod result;
mod trading;
pub use account::*;
pub use command::*;
pub use common::*;
pub use deploy::*;
pub use result::*;
pub use trading::*;
pub struct VerifiedAction {
    pub signer: Address,
    pub vault: Option<Address>,
    pub nonce: Nonce,
    pub action: ExchangeCommand,
    pub cosigners: Vec<Address>,
}
pub type ExchangeError = &'static str;
pub trait ExchangeExecutor: Send + Sync {
    fn network(&self) -> Network;
    fn execute(&self, action: VerifiedAction) -> Result<ExchangeResult, ExchangeError>;
}
