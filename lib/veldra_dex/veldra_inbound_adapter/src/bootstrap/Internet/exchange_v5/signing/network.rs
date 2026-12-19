#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Network {
    Mainnet,
    #[default]
    Testnet,
}
impl Network {
    pub fn from_env() -> std::io::Result<Self> {
        match std::env::var_os("EXCHANGE_V5_NETWORK")
            .as_deref()
            .map(std::ffi::OsStr::to_str)
        {
            Some(Some("mainnet")) => Ok(Self::Mainnet),
            Some(Some("testnet")) | None => Ok(Self::Testnet),
            _ => Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "EXCHANGE_V5_NETWORK must be mainnet or testnet",
            )),
        }
    }
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Mainnet => "Mainnet",
            Self::Testnet => "Testnet",
        }
    }
}
