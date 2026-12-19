#![expect(
    clippy::disallowed_methods,
    reason = "Wire DTO 的 Serde flatten 在入口反序列化，不进入撮合热路径"
)]
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SigningKind {
    L1,
    UserSigned,
    MultiSig,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    Order,
    Cancel,
    CancelByCloid,
    Modify,
    BatchModify,
    ScheduleCancel,
    TwapOrder,
    TwapCancel,
    TrailingStop,
    UpdateLeverage,
    UpdateIsolatedMargin,
    TopUpIsolatedOnlyMargin,
    UsdSend,
    SpotSend,
    SendAsset,
    AgentSendAsset,
    SendToEvmWithData,
    Withdraw3,
    UsdClassTransfer,
    VaultTransfer,
    Hip3LiquidatorTransfer,
    CDeposit,
    CDeposit2,
    CWithdraw,
    TokenDelegate,
    ClaimRewards,
    ApproveAgent,
    ApproveBuilderFee,
    UserDexAbstraction,
    AgentEnableDexAbstraction,
    UserSetAbstraction,
    AgentSetAbstraction,
    CreateSubAccount,
    SubAccountTransfer,
    SubAccountSpotTransfer,
    ConvertToMultiSigUser,
    Noop,
    ReserveRequestWeight,
    SetReferrer,
    EvmUserModify,
    GossipPriorityBid,
    ValidatorL1Stream,
    AuthorizeAqav2Role,
    UserOutcome,
    SpotDeploy,
    PerpDeploy,
    CSignerAction,
    CValidatorAction,
    MultiSig,
}
impl ActionKind {
    pub fn signing_kind(self) -> SigningKind {
        match self {
            Self::Order => SigningKind::L1,
            Self::Cancel => SigningKind::L1,
            Self::CancelByCloid => SigningKind::L1,
            Self::Modify => SigningKind::L1,
            Self::BatchModify => SigningKind::L1,
            Self::ScheduleCancel => SigningKind::L1,
            Self::TwapOrder => SigningKind::L1,
            Self::TwapCancel => SigningKind::L1,
            Self::TrailingStop => SigningKind::L1,
            Self::UpdateLeverage => SigningKind::L1,
            Self::UpdateIsolatedMargin => SigningKind::L1,
            Self::TopUpIsolatedOnlyMargin => SigningKind::L1,
            Self::UsdSend => SigningKind::UserSigned,
            Self::SpotSend => SigningKind::UserSigned,
            Self::SendAsset => SigningKind::UserSigned,
            Self::AgentSendAsset => SigningKind::L1,
            Self::SendToEvmWithData => SigningKind::UserSigned,
            Self::Withdraw3 => SigningKind::UserSigned,
            Self::UsdClassTransfer => SigningKind::UserSigned,
            Self::VaultTransfer => SigningKind::L1,
            Self::Hip3LiquidatorTransfer => SigningKind::L1,
            Self::CDeposit => SigningKind::UserSigned,
            Self::CDeposit2 => SigningKind::L1,
            Self::CWithdraw => SigningKind::UserSigned,
            Self::TokenDelegate => SigningKind::UserSigned,
            Self::ClaimRewards => SigningKind::L1,
            Self::ApproveAgent => SigningKind::UserSigned,
            Self::ApproveBuilderFee => SigningKind::UserSigned,
            Self::UserDexAbstraction => SigningKind::UserSigned,
            Self::AgentEnableDexAbstraction => SigningKind::L1,
            Self::UserSetAbstraction => SigningKind::UserSigned,
            Self::AgentSetAbstraction => SigningKind::L1,
            Self::CreateSubAccount => SigningKind::L1,
            Self::SubAccountTransfer => SigningKind::L1,
            Self::SubAccountSpotTransfer => SigningKind::L1,
            Self::ConvertToMultiSigUser => SigningKind::UserSigned,
            Self::Noop => SigningKind::L1,
            Self::ReserveRequestWeight => SigningKind::L1,
            Self::SetReferrer => SigningKind::L1,
            Self::EvmUserModify => SigningKind::L1,
            Self::GossipPriorityBid => SigningKind::L1,
            Self::ValidatorL1Stream => SigningKind::L1,
            Self::AuthorizeAqav2Role => SigningKind::L1,
            Self::UserOutcome => SigningKind::L1,
            Self::SpotDeploy => SigningKind::L1,
            Self::PerpDeploy => SigningKind::L1,
            Self::CSignerAction => SigningKind::L1,
            Self::CValidatorAction => SigningKind::L1,
            Self::MultiSig => SigningKind::MultiSig,
        }
    }
}

/// 签名字段与命令数据在协议中处于同一层。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserSigned<T> {
    pub signature_chain_id: SignatureChainId,
    pub hyperliquid_chain: HyperliquidChain,
    pub nonce: Nonce,
    #[serde(flatten)]
    pub command: T,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Timed<T> {
    pub signature_chain_id: SignatureChainId,
    pub hyperliquid_chain: HyperliquidChain,
    pub time: Nonce,
    #[serde(flatten)]
    pub command: T,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ExchangeAction {
    Order(OrderAction),
    Cancel(CancelAction),
    CancelByCloid(CancelByCloidAction),
    Modify(ModifyAction),
    BatchModify(BatchModifyAction),
    ScheduleCancel(ScheduleCancelAction),
    TwapOrder(TwapOrderAction),
    TwapCancel(TwapCancelAction),
    TrailingStop(TrailingStopAction),
    UpdateLeverage(UpdateLeverageAction),
    UpdateIsolatedMargin(UpdateIsolatedMarginAction),
    TopUpIsolatedOnlyMargin(TopUpIsolatedOnlyMarginAction),
    UsdSend(Timed<UsdSendAction>),
    SpotSend(Timed<SpotSendAction>),
    SendAsset(UserSigned<SendAssetAction>),
    AgentSendAsset(AgentSendAssetAction),
    SendToEvmWithData(UserSigned<SendToEvmWithDataAction>),
    Withdraw3(Timed<Withdraw3Action>),
    UsdClassTransfer(UserSigned<UsdClassTransferAction>),
    VaultTransfer(VaultTransferAction),
    Hip3LiquidatorTransfer(Hip3LiquidatorTransferAction),
    CDeposit(UserSigned<CDepositAction>),
    CDeposit2(CDeposit2Action),
    CWithdraw(UserSigned<CWithdrawAction>),
    TokenDelegate(UserSigned<TokenDelegateAction>),
    ClaimRewards(ClaimRewardsAction),
    ApproveAgent(UserSigned<ApproveAgentAction>),
    ApproveBuilderFee(UserSigned<ApproveBuilderFeeAction>),
    UserDexAbstraction(UserSigned<UserDexAbstractionAction>),
    AgentEnableDexAbstraction(AgentEnableDexAbstractionAction),
    UserSetAbstraction(UserSigned<UserSetAbstractionAction>),
    AgentSetAbstraction(AgentSetAbstractionAction),
    CreateSubAccount(CreateSubAccountAction),
    SubAccountTransfer(SubAccountTransferAction),
    SubAccountSpotTransfer(SubAccountSpotTransferAction),
    ConvertToMultiSigUser(UserSigned<ConvertToMultiSigUserAction>),
    Noop(NoopAction),
    ReserveRequestWeight(ReserveRequestWeightAction),
    SetReferrer(SetReferrerAction),
    EvmUserModify(EvmUserModifyAction),
    GossipPriorityBid(GossipPriorityBidAction),
    ValidatorL1Stream(ValidatorL1StreamAction),
    AuthorizeAqav2Role(AuthorizeAqav2RoleAction),
    UserOutcome(UserOutcomeAction),
    SpotDeploy(SpotDeployAction),
    PerpDeploy(PerpDeployAction),
    #[serde(rename = "CSignerAction")]
    CSignerAction(CSignerAction),
    #[serde(rename = "CValidatorAction")]
    CValidatorAction(CValidatorAction),
    MultiSig(Box<MultiSigAction>),
}
impl ExchangeAction {
    pub fn kind(&self) -> ActionKind {
        match self {
            Self::Order(_) => ActionKind::Order,
            Self::Cancel(_) => ActionKind::Cancel,
            Self::CancelByCloid(_) => ActionKind::CancelByCloid,
            Self::Modify(_) => ActionKind::Modify,
            Self::BatchModify(_) => ActionKind::BatchModify,
            Self::ScheduleCancel(_) => ActionKind::ScheduleCancel,
            Self::TwapOrder(_) => ActionKind::TwapOrder,
            Self::TwapCancel(_) => ActionKind::TwapCancel,
            Self::TrailingStop(_) => ActionKind::TrailingStop,
            Self::UpdateLeverage(_) => ActionKind::UpdateLeverage,
            Self::UpdateIsolatedMargin(_) => ActionKind::UpdateIsolatedMargin,
            Self::TopUpIsolatedOnlyMargin(_) => ActionKind::TopUpIsolatedOnlyMargin,
            Self::UsdSend(_) => ActionKind::UsdSend,
            Self::SpotSend(_) => ActionKind::SpotSend,
            Self::SendAsset(_) => ActionKind::SendAsset,
            Self::AgentSendAsset(_) => ActionKind::AgentSendAsset,
            Self::SendToEvmWithData(_) => ActionKind::SendToEvmWithData,
            Self::Withdraw3(_) => ActionKind::Withdraw3,
            Self::UsdClassTransfer(_) => ActionKind::UsdClassTransfer,
            Self::VaultTransfer(_) => ActionKind::VaultTransfer,
            Self::Hip3LiquidatorTransfer(_) => ActionKind::Hip3LiquidatorTransfer,
            Self::CDeposit(_) => ActionKind::CDeposit,
            Self::CDeposit2(_) => ActionKind::CDeposit2,
            Self::CWithdraw(_) => ActionKind::CWithdraw,
            Self::TokenDelegate(_) => ActionKind::TokenDelegate,
            Self::ClaimRewards(_) => ActionKind::ClaimRewards,
            Self::ApproveAgent(_) => ActionKind::ApproveAgent,
            Self::ApproveBuilderFee(_) => ActionKind::ApproveBuilderFee,
            Self::UserDexAbstraction(_) => ActionKind::UserDexAbstraction,
            Self::AgentEnableDexAbstraction(_) => ActionKind::AgentEnableDexAbstraction,
            Self::UserSetAbstraction(_) => ActionKind::UserSetAbstraction,
            Self::AgentSetAbstraction(_) => ActionKind::AgentSetAbstraction,
            Self::CreateSubAccount(_) => ActionKind::CreateSubAccount,
            Self::SubAccountTransfer(_) => ActionKind::SubAccountTransfer,
            Self::SubAccountSpotTransfer(_) => ActionKind::SubAccountSpotTransfer,
            Self::ConvertToMultiSigUser(_) => ActionKind::ConvertToMultiSigUser,
            Self::Noop(_) => ActionKind::Noop,
            Self::ReserveRequestWeight(_) => ActionKind::ReserveRequestWeight,
            Self::SetReferrer(_) => ActionKind::SetReferrer,
            Self::EvmUserModify(_) => ActionKind::EvmUserModify,
            Self::GossipPriorityBid(_) => ActionKind::GossipPriorityBid,
            Self::ValidatorL1Stream(_) => ActionKind::ValidatorL1Stream,
            Self::AuthorizeAqav2Role(_) => ActionKind::AuthorizeAqav2Role,
            Self::UserOutcome(_) => ActionKind::UserOutcome,
            Self::SpotDeploy(_) => ActionKind::SpotDeploy,
            Self::PerpDeploy(_) => ActionKind::PerpDeploy,
            Self::CSignerAction(_) => ActionKind::CSignerAction,
            Self::CValidatorAction(_) => ActionKind::CValidatorAction,
            Self::MultiSig(_) => ActionKind::MultiSig,
        }
    }
    pub fn signing_kind(&self) -> SigningKind {
        self.kind().signing_kind()
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MultiSigAction {
    pub signature_chain_id: SignatureChainId,
    pub signatures: Vec<Signature>,
    pub payload: MultiSigPayload,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MultiSigPayload {
    pub multi_sig_user: Address,
    pub outer_signer: Address,
    pub action: ExchangeAction,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Signature {
    pub r: SignatureScalar,
    pub s: SignatureScalar,
    pub v: RecoveryId,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "u8")]
pub struct RecoveryId(u8);
impl RecoveryId {
    pub fn parity(&self) -> u8 {
        match self.0 {
            27 | 0 => 0,
            _ => 1,
        }
    }
}
impl TryFrom<u8> for RecoveryId {
    type Error = &'static str;
    fn try_from(n: u8) -> Result<Self, Self::Error> {
        match n {
            0 | 1 | 27 | 28 => Ok(Self(n)),
            _ => Err("Invalid recovery ID"),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum HyperliquidChain {
    Mainnet,
    Testnet,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct SignatureChainId(String);
impl Default for SignatureChainId {
    fn default() -> Self {
        Self(String::from("0x66eee"))
    }
}
impl TryFrom<String> for SignatureChainId {
    type Error = &'static str;
    fn try_from(v: String) -> Result<Self, Self::Error> {
        u64::from_str_radix(v.strip_prefix("0x").ok_or("Invalid chain")?, 16)
            .map_err(|_| "Invalid chain")?;
        Ok(Self(v))
    }
}
