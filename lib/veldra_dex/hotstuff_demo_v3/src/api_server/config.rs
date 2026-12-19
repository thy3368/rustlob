use std::net::SocketAddr;
use std::time::Duration;

use example_veldra_api_gateway::{Config, Network};

pub const LOCAL: &str = "0x7e5f4552091a69125d5dfcb7b8c2659029395bdf";
pub struct Settings {
    pub addr: SocketAddr,
    pub network: Network,
    pub buyer: String,
    pub timeout: Duration,
}
impl Settings {
    pub fn load() -> crate::Result<Self> {
        let c = Config::from_env()?;
        let addr = if std::env::var_os("VELDRA_GATEWAY_ADDR").is_some() {
            c.addr
        } else {
            ([127, 0, 0, 1], 39006).into()
        };
        let buyer = match c.accounts.as_slice() {
            [] if std::env::var_os("VELDRA_ACCOUNTS").is_none() => LOCAL.to_owned(),
            [s] if s.len() == 42
                && s.starts_with("0x")
                && s[2..].bytes().all(|b| b.is_ascii_hexdigit()) =>
            {
                s.clone()
            }
            _ => return Err("VELDRA_ACCOUNTS 必须是单个以 0x 开头的 20 字节地址".into()),
        };
        Ok(Self {
            addr,
            network: c.network,
            buyer,
            timeout: Duration::from_secs(15),
        })
    }
}
