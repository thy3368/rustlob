use serde::Deserialize;

use super::Address;

#[derive(Debug, Deserialize)]
pub struct Dex {
    #[serde(default)]
    pub dex: String,
}
#[derive(Debug, Deserialize)]
pub struct UserDex {
    pub user: Address,
    #[serde(default)]
    pub dex: String,
}
