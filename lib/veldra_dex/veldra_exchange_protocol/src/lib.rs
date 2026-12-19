mod account;
mod action;
mod common;
mod deploy;
mod info;
mod request;
mod response;
pub mod signing;
mod trading;
mod validation;
mod ws;

pub use account::*;
pub use action::*;
pub use common::*;
pub use deploy::*;
pub use info::*;
pub use request::*;
pub use response::*;
pub use serde::{Deserialize, Serialize};
pub use serde_json;
pub use signing::*;
pub use trading::*;
pub use ws::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Network {
    Mainnet,
    Testnet,
}
