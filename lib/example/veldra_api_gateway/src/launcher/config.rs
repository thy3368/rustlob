#![expect(
    clippy::disallowed_methods,
    reason = "离线协议层使用 JSON 编解码、Tokio 宏与同步内存状态，未进入撮合热路径"
)]
use std::env;
use std::net::SocketAddr;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Network {
    Mainnet,
    Testnet,
}
#[derive(Clone)]
pub struct Config {
    pub addr: SocketAddr,
    pub network: Network,
    pub accounts: Vec<String>,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            addr: ([127, 0, 0, 1], 8080).into(),
            network: Network::Testnet,
            accounts: vec![],
        }
    }
}
impl Config {
    pub fn from_env() -> Result<Self, Box<dyn std::error::Error>> {
        let mut c = Self::default();
        if let Ok(s) = env::var("VELDRA_GATEWAY_ADDR") {
            c.addr = s.parse()?
        }
        c.network = match env::var("VELDRA_NETWORK").as_deref() {
            Ok("mainnet") => Network::Mainnet,
            Ok("testnet") | Err(env::VarError::NotPresent) => Network::Testnet,
            _ => return Err("invalid VELDRA_NETWORK".into()),
        };
        if let Ok(s) = env::var("VELDRA_ACCOUNTS") {
            c.accounts = s.split(',').map(|v| v.trim().to_lowercase()).collect()
        }
        Ok(c)
    }
}
