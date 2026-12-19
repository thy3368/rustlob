pub(super) mod action_hash;
mod eip712;
mod l1;
pub(super) mod msgpack;
mod network;
mod recover;
mod signature;
mod user_signed;
pub use network::Network;
pub use recover::{RecoveredExchangeRequestV5, recover_exchange_request};

use super::{ExchangeActionV5, ExchangeRequestV5, ExchangeV5Error, SignatureV5};
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum SigningScheme {
    L1,
    UserSigned,
}
impl ExchangeActionV5 {
    pub fn signing_scheme(&self) -> Result<SigningScheme, ExchangeV5Error> {
        use ExchangeActionV5::*;
        let unsupported = match self {
            Order { .. }
            | BatchModify { .. }
            | Cancel { .. }
            | CancelByCloid { .. }
            | ScheduleCancel { .. }
            | UpdateLeverage { .. }
            | UpdateIsolatedMargin { .. }
            | VaultTransfer { .. }
            | AgentEnableDexAbstraction {}
            | AgentSetAbstraction { .. }
            | Noop {} => return Ok(SigningScheme::L1),
            UsdSend { .. }
            | Withdraw3 { .. }
            | SpotSend { .. }
            | UsdClassTransfer { .. }
            | SendAsset { .. }
            | ApproveAgent { .. }
            | ApproveBuilderFee { .. }
            | TokenDelegate { .. }
            | UserDexAbstraction { .. }
            | UserSetAbstraction { .. } => return Ok(SigningScheme::UserSigned),
            AgentSendAsset(_) => "agentSendAsset",
            AuthorizeAqav2Role(_) => "authorizeAqav2Role",
            CDeposit(_) => "cDeposit",
            CWithdraw(_) => "cWithdraw",
            ClaimRewards(_) => "claimRewards",
            Hip3LiquidatorTransfer(_) => "hip3LiquidatorTransfer",
            Modify(_) => "modify",
            ReserveRequestWeight(_) => "reserveRequestWeight",
            SendToEvmWithData(_) => "sendToEvmWithData",
            TopUpIsolatedOnlyMargin(_) => "topUpIsolatedOnlyMargin",
            TwapCancel(_) => "twapCancel",
            TwapOrder(_) => "twapOrder",
            UserOutcome(_) => "userOutcome",
            ValidatorL1Stream(_) => "validatorL1Stream",
            Unknown => "unknown",
        };
        Err(ExchangeV5Error::UnsupportedActionType(
            unsupported.to_owned(),
        ))
    }
}
