//! Checked-in codec generated from `schema/exchange_v2.xml`.
//!
//! The layout follows SBE little-endian message headers. Keeping this small generated surface in
//! the repository makes the wire version reproducible and avoids build-time Java tooling.

pub const SCHEMA_ID: u16 = 4100;
pub const SCHEMA_VERSION: u16 = 1;
pub const MESSAGE_HEADER_LEN: usize = 8;
pub const REQUEST_FIXED_BLOCK_LEN: u16 = 22;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum RequestTemplate {
    AgentEnableDexAbstraction = 1,
    AgentSendAsset = 2,
    AgentSetAbstraction = 3,
    ApproveAgent = 4,
    ApproveBuilderFee = 5,
    AuthorizeAqav2Role = 6,
    BatchModify = 7,
    CDeposit = 8,
    CWithdraw = 9,
    Cancel = 10,
    CancelByCloid = 11,
    ClaimRewards = 12,
    Hip3LiquidatorTransfer = 13,
    Modify = 14,
    Noop = 15,
    Order = 16,
    ReserveRequestWeight = 17,
    ScheduleCancel = 18,
    SendAsset = 19,
    SendToEvmWithData = 20,
    SpotSend = 21,
    TokenDelegate = 22,
    TopUpIsolatedOnlyMargin = 23,
    TwapCancel = 24,
    TwapOrder = 25,
    UpdateIsolatedMargin = 26,
    UpdateLeverage = 27,
    UsdClassTransfer = 28,
    UsdSend = 29,
    UserDexAbstraction = 30,
    UserOutcome = 31,
    UserSetAbstraction = 32,
    ValidatorL1Stream = 33,
    VaultTransfer = 34,
    Withdraw3 = 35,
}

impl TryFrom<u16> for RequestTemplate {
    type Error = ();

    fn try_from(value: u16) -> Result<Self, Self::Error> {
        const TEMPLATES: [RequestTemplate; 35] = [
            RequestTemplate::AgentEnableDexAbstraction,
            RequestTemplate::AgentSendAsset,
            RequestTemplate::AgentSetAbstraction,
            RequestTemplate::ApproveAgent,
            RequestTemplate::ApproveBuilderFee,
            RequestTemplate::AuthorizeAqav2Role,
            RequestTemplate::BatchModify,
            RequestTemplate::CDeposit,
            RequestTemplate::CWithdraw,
            RequestTemplate::Cancel,
            RequestTemplate::CancelByCloid,
            RequestTemplate::ClaimRewards,
            RequestTemplate::Hip3LiquidatorTransfer,
            RequestTemplate::Modify,
            RequestTemplate::Noop,
            RequestTemplate::Order,
            RequestTemplate::ReserveRequestWeight,
            RequestTemplate::ScheduleCancel,
            RequestTemplate::SendAsset,
            RequestTemplate::SendToEvmWithData,
            RequestTemplate::SpotSend,
            RequestTemplate::TokenDelegate,
            RequestTemplate::TopUpIsolatedOnlyMargin,
            RequestTemplate::TwapCancel,
            RequestTemplate::TwapOrder,
            RequestTemplate::UpdateIsolatedMargin,
            RequestTemplate::UpdateLeverage,
            RequestTemplate::UsdClassTransfer,
            RequestTemplate::UsdSend,
            RequestTemplate::UserDexAbstraction,
            RequestTemplate::UserOutcome,
            RequestTemplate::UserSetAbstraction,
            RequestTemplate::ValidatorL1Stream,
            RequestTemplate::VaultTransfer,
            RequestTemplate::Withdraw3,
        ];
        TEMPLATES
            .get(usize::from(value.saturating_sub(1)))
            .copied()
            .filter(|template| *template as u16 == value)
            .ok_or(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MessageHeader {
    pub block_length: u16,
    pub template_id: u16,
    pub schema_id: u16,
    pub version: u16,
}

impl MessageHeader {
    pub fn decode(input: &[u8]) -> Option<Self> {
        Some(Self {
            block_length: u16::from_le_bytes(input.get(0..2)?.try_into().ok()?),
            template_id: u16::from_le_bytes(input.get(2..4)?.try_into().ok()?),
            schema_id: u16::from_le_bytes(input.get(4..6)?.try_into().ok()?),
            version: u16::from_le_bytes(input.get(6..8)?.try_into().ok()?),
        })
    }

    pub fn encode(self, output: &mut Vec<u8>) {
        output.extend_from_slice(&self.block_length.to_le_bytes());
        output.extend_from_slice(&self.template_id.to_le_bytes());
        output.extend_from_slice(&self.schema_id.to_le_bytes());
        output.extend_from_slice(&self.version.to_le_bytes());
    }
}
