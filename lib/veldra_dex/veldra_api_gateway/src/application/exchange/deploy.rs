use super::*;
/// 嵌套参数 SplitOutcome。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SplitOutcome {
    pub outcome: u64,
    pub amount: Amount,
}
/// 嵌套参数 MergeOutcome。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct MergeOutcome {
    pub outcome: u64,
    #[serde(deserialize_with = "Option::deserialize")]
    pub amount: Option<Amount>,
}
/// 嵌套参数 MergeQuestion。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct MergeQuestion {
    pub question: u64,
    #[serde(deserialize_with = "Option::deserialize")]
    pub amount: Option<Amount>,
}
/// 嵌套参数 NegateOutcome。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct NegateOutcome {
    pub question: u64,
    pub outcome: u64,
    pub amount: Amount,
}
/// 嵌套参数 RegisterToken。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RegisterToken {
    pub spec: TokenSpec,
    pub max_gas: u64,
    pub full_name: String,
}
/// 嵌套参数 TokenSpec。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TokenSpec {
    pub name: String,
    pub sz_decimals: u64,
    pub wei_decimals: u64,
}
/// 嵌套参数 UserGenesis。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct UserGenesis {
    pub token: u64,
    pub user_and_wei: Vec<(Address, String)>,
    pub existing_token_and_wei: Vec<(u64, String)>,
}
/// 嵌套参数 FreezeUser。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FreezeUser {
    pub token: u64,
    pub user: Address,
    pub freeze: bool,
}
/// 嵌套参数 TokenRef。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TokenRef {
    pub token: u64,
}
/// 嵌套参数 Genesis。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Genesis {
    pub token: u64,
    pub max_supply: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_hyperliquidity: Option<bool>,
}
/// 嵌套参数 RegisterSpot。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RegisterSpot {
    pub tokens: [u64; 2],
}
/// 嵌套参数 RegisterHyperliquidity。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RegisterHyperliquidity {
    pub spot: u64,
    pub start_px: Price,
    pub order_sz: Size,
    pub n_orders: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub n_seeded_levels: Option<u64>,
}
/// 嵌套参数 DeployerFee。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct DeployerFee {
    pub token: u64,
    pub share: String,
}
/// 嵌套参数 RegisterAsset。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RegisterAsset {
    pub max_gas: Option<u64>,
    pub asset_request: AssetRequest,
    pub dex: String,
    pub schema: Option<DexSchema>,
}
/// 嵌套参数 AssetRequest。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AssetRequest {
    pub coin: String,
    pub sz_decimals: u64,
    pub oracle_px: Price,
    pub margin_table_id: u64,
    pub only_isolated: bool,
}
/// 嵌套参数 DexSchema。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct DexSchema {
    pub full_name: String,
    pub collateral_token: u64,
    pub oracle_updater: Option<Address>,
}
/// 嵌套参数 SetOracle。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SetOracle {
    pub dex: String,
    pub oracle_pxs: Vec<(String, Price)>,
    pub mark_pxs: Vec<Vec<(String, Price)>>,
    pub external_perp_pxs: Vec<(String, Price)>,
}
/// 嵌套参数 RegisterValidator。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegisterValidator {
    pub profile: ValidatorProfile,
    pub unjailed: bool,
    pub initial_wei: Wei,
}
/// 嵌套参数 ValidatorProfile。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidatorProfile {
    pub node_ip: NodeIp,
    pub name: String,
    pub description: String,
    pub delegations_disabled: bool,
    pub commission_bps: u64,
    pub signer: Address,
}
/// 嵌套参数 ChangeProfile。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeProfile {
    pub node_ip: Option<NodeIp>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub unjailed: Option<bool>,
    pub disable_delegations: Option<bool>,
    pub commission_bps: Option<u64>,
    pub signer: Option<Address>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UserOutcomeAction {
    SplitOutcome(SplitOutcome),
    MergeOutcome(MergeOutcome),
    MergeQuestion(MergeQuestion),
    NegateOutcome(NegateOutcome),
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SpotDeployAction {
    RegisterToken2(RegisterToken),
    UserGenesis(UserGenesis),
    EnableFreezePrivilege(TokenRef),
    FreezeUser(FreezeUser),
    RevokeFreezePrivilege(TokenRef),
    EnableQuoteToken(TokenRef),
    Genesis(Genesis),
    RegisterSpot(RegisterSpot),
    RegisterHyperliquidity(RegisterHyperliquidity),
    SetDeployerTradingFeeShare(DeployerFee),
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PerpDeployAction {
    RegisterAsset(RegisterAsset),
    SetOracle(SetOracle),
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CSignerAction {
    JailSelf(()),
    UnjailSelf(()),
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CValidatorAction {
    Register(RegisterValidator),
    ChangeProfile(ChangeProfile),
    Unregister(()),
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum NodeIp {
    Ip(String),
}
