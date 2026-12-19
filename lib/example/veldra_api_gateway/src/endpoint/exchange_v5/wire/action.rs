#![expect(
    clippy::disallowed_methods,
    reason = "Wire DTO 的 Serde flatten 在入口反序列化，不进入撮合热路径"
)]
use super::*;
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
    pub fn into_command(self) -> Result<ExchangeCommand, &'static str> {
        match self {
            Self::Order(v) => Ok(ExchangeCommand::Order(v)),
            Self::Cancel(v) => Ok(ExchangeCommand::Cancel(v)),
            Self::CancelByCloid(v) => Ok(ExchangeCommand::CancelByCloid(v)),
            Self::Modify(v) => Ok(ExchangeCommand::Modify(v)),
            Self::BatchModify(v) => Ok(ExchangeCommand::BatchModify(v)),
            Self::ScheduleCancel(v) => Ok(ExchangeCommand::ScheduleCancel(v)),
            Self::TwapOrder(v) => Ok(ExchangeCommand::TwapOrder(v)),
            Self::TwapCancel(v) => Ok(ExchangeCommand::TwapCancel(v)),
            Self::TrailingStop(v) => Ok(ExchangeCommand::TrailingStop(v)),
            Self::UpdateLeverage(v) => Ok(ExchangeCommand::UpdateLeverage(v)),
            Self::UpdateIsolatedMargin(v) => Ok(ExchangeCommand::UpdateIsolatedMargin(v)),
            Self::TopUpIsolatedOnlyMargin(v) => Ok(ExchangeCommand::TopUpIsolatedOnlyMargin(v)),
            Self::UsdSend(v) => Ok(ExchangeCommand::UsdSend(v.command)),
            Self::SpotSend(v) => Ok(ExchangeCommand::SpotSend(v.command)),
            Self::SendAsset(v) => Ok(ExchangeCommand::SendAsset(v.command)),
            Self::AgentSendAsset(v) => Ok(ExchangeCommand::AgentSendAsset(v)),
            Self::SendToEvmWithData(v) => Ok(ExchangeCommand::SendToEvmWithData(v.command)),
            Self::Withdraw3(v) => Ok(ExchangeCommand::Withdraw3(v.command)),
            Self::UsdClassTransfer(v) => Ok(ExchangeCommand::UsdClassTransfer(v.command)),
            Self::VaultTransfer(v) => Ok(ExchangeCommand::VaultTransfer(v)),
            Self::Hip3LiquidatorTransfer(v) => Ok(ExchangeCommand::Hip3LiquidatorTransfer(v)),
            Self::CDeposit(v) => Ok(ExchangeCommand::CDeposit(v.command)),
            Self::CDeposit2(v) => Ok(ExchangeCommand::CDeposit2(v)),
            Self::CWithdraw(v) => Ok(ExchangeCommand::CWithdraw(v.command)),
            Self::TokenDelegate(v) => Ok(ExchangeCommand::TokenDelegate(v.command)),
            Self::ClaimRewards(v) => Ok(ExchangeCommand::ClaimRewards(v)),
            Self::ApproveAgent(v) => Ok(ExchangeCommand::ApproveAgent(v.command)),
            Self::ApproveBuilderFee(v) => Ok(ExchangeCommand::ApproveBuilderFee(v.command)),
            Self::UserDexAbstraction(v) => Ok(ExchangeCommand::UserDexAbstraction(v.command)),
            Self::AgentEnableDexAbstraction(v) => Ok(ExchangeCommand::AgentEnableDexAbstraction(v)),
            Self::UserSetAbstraction(v) => Ok(ExchangeCommand::UserSetAbstraction(v.command)),
            Self::AgentSetAbstraction(v) => Ok(ExchangeCommand::AgentSetAbstraction(v)),
            Self::CreateSubAccount(v) => Ok(ExchangeCommand::CreateSubAccount(v)),
            Self::SubAccountTransfer(v) => Ok(ExchangeCommand::SubAccountTransfer(v)),
            Self::SubAccountSpotTransfer(v) => Ok(ExchangeCommand::SubAccountSpotTransfer(v)),
            Self::ConvertToMultiSigUser(v) => Ok(ExchangeCommand::ConvertToMultiSigUser(v.command)),
            Self::Noop(v) => Ok(ExchangeCommand::Noop(v)),
            Self::ReserveRequestWeight(v) => Ok(ExchangeCommand::ReserveRequestWeight(v)),
            Self::SetReferrer(v) => Ok(ExchangeCommand::SetReferrer(v)),
            Self::EvmUserModify(v) => Ok(ExchangeCommand::EvmUserModify(v)),
            Self::GossipPriorityBid(v) => Ok(ExchangeCommand::GossipPriorityBid(v)),
            Self::ValidatorL1Stream(v) => Ok(ExchangeCommand::ValidatorL1Stream(v)),
            Self::AuthorizeAqav2Role(v) => Ok(ExchangeCommand::AuthorizeAqav2Role(v)),
            Self::UserOutcome(v) => Ok(ExchangeCommand::UserOutcome(v)),
            Self::SpotDeploy(v) => Ok(ExchangeCommand::SpotDeploy(v)),
            Self::PerpDeploy(v) => Ok(ExchangeCommand::PerpDeploy(v)),
            Self::CSignerAction(v) => Ok(ExchangeCommand::CSignerAction(v)),
            Self::CValidatorAction(v) => Ok(ExchangeCommand::CValidatorAction(v)),
            Self::MultiSig(_) => Err("MultiSig requires verification"),
        }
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
