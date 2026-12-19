use super::*;
/// 交易命令 UpdateLeverage。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct UpdateLeverageAction {
    pub asset: AssetId,
    pub is_cross: bool,
    pub leverage: u64,
}
/// 交易命令 UpdateIsolatedMargin。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct UpdateIsolatedMarginAction {
    pub asset: AssetId,
    pub is_buy: bool,
    pub ntli: MarginDelta,
}
/// 交易命令 TopUpIsolatedOnlyMargin。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TopUpIsolatedOnlyMarginAction {
    pub asset: AssetId,
    pub leverage: ProtocolNumber,
}
/// 交易命令 UsdSend。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct UsdSendAction {
    pub destination: Address,
    pub amount: Amount,
}
/// 交易命令 SpotSend。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SpotSendAction {
    pub destination: Address,
    pub token: String,
    pub amount: Amount,
}
/// 交易命令 SendAsset。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SendAssetAction {
    pub destination: Address,
    pub source_dex: String,
    pub destination_dex: String,
    pub token: String,
    pub amount: Amount,
    pub from_sub_account: SubAccount,
}
/// 交易命令 AgentSendAsset。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentSendAssetAction {
    pub destination: Address,
    pub source_dex: String,
    pub destination_dex: String,
    pub token: String,
    pub amount: Amount,
    pub from_sub_account: SubAccount,
}
/// 交易命令 SendToEvmWithData。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SendToEvmWithDataAction {
    pub token: String,
    pub amount: Amount,
    pub source_dex: String,
    pub destination_recipient: String,
    pub address_encoding: AddressEncoding,
    pub destination_chain_id: u64,
    pub gas_limit: u64,
    pub data: HexData,
}
/// 交易命令 Withdraw3。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Withdraw3Action {
    pub destination: Address,
    pub amount: Amount,
}
/// 交易命令 UsdClassTransfer。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct UsdClassTransferAction {
    pub amount: Amount,
    pub to_perp: bool,
}
/// 交易命令 VaultTransfer。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct VaultTransferAction {
    pub vault_address: Address,
    pub is_deposit: bool,
    pub usd: UsdMicros,
}
/// 交易命令 Hip3LiquidatorTransfer。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Hip3LiquidatorTransferAction {
    pub dex: String,
    pub ntl: ProtocolNumber,
    pub is_deposit: bool,
}
/// 交易命令 CDeposit。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CDepositAction {
    pub wei: Wei,
}
/// 交易命令 CDeposit2。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CDeposit2Action {
    pub wei: Wei,
}
/// 交易命令 CWithdraw。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CWithdrawAction {
    pub wei: Wei,
}
/// 交易命令 TokenDelegate。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TokenDelegateAction {
    pub validator: Address,
    pub wei: Wei,
    pub is_undelegate: bool,
}
/// 交易命令 ClaimRewards。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ClaimRewardsAction {}
/// 交易命令 ApproveAgent。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ApproveAgentAction {
    pub agent_address: Address,
    pub agent_name: Option<String>,
}
/// 交易命令 ApproveBuilderFee。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ApproveBuilderFeeAction {
    pub builder: Address,
    pub max_fee_rate: String,
}
/// 交易命令 UserDexAbstraction。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct UserDexAbstractionAction {
    pub user: Address,
    pub enabled: bool,
}
/// 交易命令 AgentEnableDexAbstraction。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentEnableDexAbstractionAction {}
/// 交易命令 UserSetAbstraction。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct UserSetAbstractionAction {
    pub user: Address,
    pub abstraction: Abstraction,
}
/// 交易命令 AgentSetAbstraction。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentSetAbstractionAction {
    pub abstraction: AgentAbstraction,
}
/// 交易命令 CreateSubAccount。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CreateSubAccountAction {
    pub name: String,
}
/// 交易命令 SubAccountTransfer。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SubAccountTransferAction {
    pub sub_account_user: Address,
    pub is_deposit: bool,
    pub usd: UsdMicros,
}
/// 交易命令 SubAccountSpotTransfer。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SubAccountSpotTransferAction {
    pub sub_account_user: Address,
    pub is_deposit: bool,
    pub token: String,
    pub amount: Amount,
}
/// 交易命令 ConvertToMultiSigUser。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ConvertToMultiSigUserAction {
    #[serde(with = "encoded_signers")]
    pub signers: SignerConfig,
}
/// 交易命令 Noop。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct NoopAction {}
/// 交易命令 ReserveRequestWeight。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ReserveRequestWeightAction {
    pub weight: u64,
}
/// 交易命令 SetReferrer。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SetReferrerAction {
    pub code: String,
}
/// 交易命令 EvmUserModify。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct EvmUserModifyAction {
    pub using_big_blocks: bool,
}
/// 交易命令 GossipPriorityBid。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct GossipPriorityBidAction {
    pub slot_id: u64,
    pub ip: String,
    pub max_gas: u64,
}
/// 交易命令 ValidatorL1Stream。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ValidatorL1StreamAction {
    pub risk_free_rate: String,
}
/// 交易命令 AuthorizeAqav2Role。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AuthorizeAqav2RoleAction {
    pub token: u64,
    pub role: Role,
}
/// 嵌套参数 SignerConfig。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SignerConfig {
    pub authorized_users: Vec<Address>,
    pub threshold: u64,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Technical,
    Treasury,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AddressEncoding {
    Hex,
    Base58,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Abstraction {
    Disabled,
    UnifiedAccount,
    PortfolioMargin,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentAbstraction {
    I,
    U,
    P,
}
mod encoded_signers {
    use super::*;
    pub fn serialize<S: serde::Serializer>(v: &SignerConfig, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&serde_json::to_string(v).map_err(serde::ser::Error::custom)?)
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<SignerConfig, D::Error> {
        serde_json::from_str(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}
