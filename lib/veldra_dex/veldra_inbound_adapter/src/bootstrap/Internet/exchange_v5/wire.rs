use serde::{Deserialize, Serialize};
use serde_json::Value;
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExchangeRequestV5 {
    pub action: ExchangeActionV5,
    pub nonce: u64,
    pub signature: SignatureV5,
    pub vault_address: Option<String>,
    pub expires_after: Option<u64>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignatureV5 {
    pub r: String,
    pub s: String,
    pub v: u64,
}

// L1 的声明顺序就是 SDK MessagePack 的字段顺序。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum ExchangeActionV5 {
    Order {
        orders: Vec<Order>,
        grouping: Grouping,
        #[serde(skip_serializing_if = "Option::is_none")]
        builder: Option<Builder>,
    },
    BatchModify {
        modifies: Vec<Modification>,
    },
    Cancel {
        cancels: Vec<Cancel>,
    },
    CancelByCloid {
        cancels: Vec<CloidCancel>,
    },
    ScheduleCancel {
        #[serde(skip_serializing_if = "Option::is_none")]
        time: Option<u64>,
    },
    UpdateLeverage {
        asset: u32,
        is_cross: bool,
        leverage: u64,
    },
    UpdateIsolatedMargin {
        asset: u32,
        is_buy: bool,
        ntli: i64,
    },
    VaultTransfer {
        vault_address: String,
        is_deposit: bool,
        usd: u64,
    },
    AgentEnableDexAbstraction {},
    AgentSetAbstraction {
        abstraction: String,
    },
    Noop {},
    UsdSend {
        hyperliquid_chain: String,
        signature_chain_id: String,
        destination: String,
        amount: String,
        time: u64,
    },
    Withdraw3 {
        hyperliquid_chain: String,
        signature_chain_id: String,
        destination: String,
        amount: String,
        time: u64,
    },
    SpotSend {
        hyperliquid_chain: String,
        signature_chain_id: String,
        destination: String,
        token: String,
        amount: String,
        time: u64,
    },
    UsdClassTransfer {
        hyperliquid_chain: String,
        signature_chain_id: String,
        amount: String,
        to_perp: bool,
        nonce: u64,
    },
    SendAsset {
        hyperliquid_chain: String,
        signature_chain_id: String,
        destination: String,
        source_dex: String,
        destination_dex: String,
        token: String,
        amount: String,
        from_sub_account: String,
        nonce: u64,
    },
    ApproveAgent {
        hyperliquid_chain: String,
        signature_chain_id: String,
        agent_address: String,
        agent_name: Option<String>,
        nonce: u64,
    },
    ApproveBuilderFee {
        hyperliquid_chain: String,
        signature_chain_id: String,
        max_fee_rate: String,
        builder: String,
        nonce: u64,
    },
    TokenDelegate {
        hyperliquid_chain: String,
        signature_chain_id: String,
        validator: String,
        wei: u64,
        is_undelegate: bool,
        nonce: u64,
    },
    UserDexAbstraction {
        hyperliquid_chain: String,
        signature_chain_id: String,
        user: String,
        enabled: bool,
        nonce: u64,
    },
    UserSetAbstraction {
        hyperliquid_chain: String,
        signature_chain_id: String,
        user: String,
        abstraction: String,
        nonce: u64,
    },
    // 缺少 SDK 签名依据，仅识别名称。
    AgentSendAsset(Value),
    AuthorizeAqav2Role(Value),
    CDeposit(Value),
    CWithdraw(Value),
    ClaimRewards(Value),
    Hip3LiquidatorTransfer(Value),
    Modify(Value),
    ReserveRequestWeight(Value),
    SendToEvmWithData(Value),
    TopUpIsolatedOnlyMargin(Value),
    TwapCancel(Value),
    TwapOrder(Value),
    UserOutcome(Value),
    ValidatorL1Stream(Value),
    #[serde(other)]
    Unknown,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Order {
    a: u32,
    b: bool,
    p: String,
    s: String,
    r: bool,
    t: OrderType,
    #[serde(skip_serializing_if = "Option::is_none")]
    c: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum OrderType {
    Limit {
        tif: String,
    },
    Trigger {
        is_market: bool,
        trigger_px: String,
        tpsl: String,
    },
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Builder {
    b: String,
    f: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Modification {
    oid: OrderId,
    order: Order,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum OrderId {
    Number(u64),
    Cloid(String),
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cancel {
    a: u32,
    o: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CloidCancel {
    asset: u32,
    cloid: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Grouping {
    Named(String),
    Priority { p: u64 },
}
