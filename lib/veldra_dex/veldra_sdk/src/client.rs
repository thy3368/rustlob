#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "SDK 请求边界需要读取时钟、构造 JSON 请求并格式化 HTTP URL"
)]

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use serde_json::value::RawValue;
use veldra_exchange_protocol::{
    ExchangeAction, ExchangeRequest, ExchangeResponse, ExchangeResult, Network, Nonce, TimestampMs,
    signing,
};

use crate::{ClientConfig, ExchangeClientError, NonceProvider, SharedNonce, Signer};

#[derive(Debug, Clone, Default)]
pub struct RequestOptions {
    pub nonce: Option<u64>,
    pub vault_address: Option<veldra_exchange_protocol::Address>,
    pub expires_after: Option<u64>,
}

#[derive(Debug)]
pub struct SignedExchangeRequest {
    pub request: ExchangeRequest,
}

#[derive(Clone)]
pub struct ExchangeClient {
    config: ClientConfig,
    http: reqwest::Client,
    signer: Arc<dyn Signer>,
    nonce: Arc<dyn NonceProvider>,
}

impl ExchangeClient {
    pub async fn sign_multi_sig_participant(
        &self,
        action: ExchangeAction,
        multi_sig_user: veldra_exchange_protocol::Address,
        outer_signer: veldra_exchange_protocol::Address,
        options: RequestOptions,
    ) -> Result<veldra_exchange_protocol::Signature, ExchangeClientError> {
        action.validate().map_err(ExchangeClientError::Validation)?;
        let nonce = options.nonce.unwrap_or_else(|| self.nonce.next_nonce());
        let mut action = serde_json::to_value(action)?;
        let kind = action
            .get("type")
            .and_then(|value| value.as_str())
            .ok_or(ExchangeClientError::Signing("invalid action"))?
            .to_owned();
        let digest = if action_kind_user_signed(&kind) {
            if options.vault_address.is_some() || options.expires_after.is_some() {
                return Err(ExchangeClientError::Signing(
                    "user-signed multisig actions do not support vault or expiry",
                ));
            }
            let fields = action
                .as_object_mut()
                .ok_or(ExchangeClientError::Signing("invalid action"))?;
            fields.insert("signatureChainId".into(), json!(self.config.chain_id));
            fields.insert(
                "hyperliquidChain".into(),
                json!(match self.config.network {
                    Network::Mainnet => "Mainnet",
                    Network::Testnet => "Testnet",
                }),
            );
            let nonce_field = if matches!(kind.as_str(), "usdSend" | "spotSend" | "withdraw3") {
                "time"
            } else {
                "nonce"
            };
            fields.insert(nonce_field.into(), json!(nonce));
            fields.insert("payloadMultiSigUser".into(), json!(multi_sig_user));
            fields.insert("outerSigner".into(), json!(outer_signer));
            signing::multi_sig_user_digest(&action, self.config.network, nonce)
        } else {
            signing::digest(
                &json!([multi_sig_user, outer_signer, action]),
                self.config.network,
                options
                    .vault_address
                    .as_ref()
                    .map(ToString::to_string)
                    .as_deref(),
                nonce,
                options.expires_after,
            )
        }
        .map_err(ExchangeClientError::Signing)?;
        self.signer
            .sign_digest(digest)
            .map_err(ExchangeClientError::Signing)
    }

    pub fn builder() -> ExchangeClientBuilder {
        ExchangeClientBuilder::default()
    }

    pub fn with_options(&self, options: RequestOptions) -> ExchangeClientWithOptions {
        ExchangeClientWithOptions {
            client: self.clone(),
            options,
        }
    }

    pub async fn sign(
        &self,
        action: ExchangeAction,
        options: RequestOptions,
    ) -> Result<ExchangeRequest, ExchangeClientError> {
        action.validate().map_err(ExchangeClientError::Validation)?;
        let nonce = options.nonce.unwrap_or_else(|| self.nonce.next_nonce());
        let mut action = serde_json::to_value(action)?;
        let kind = action
            .get("type")
            .and_then(|v| v.as_str())
            .ok_or(ExchangeClientError::Signing("invalid action"))?
            .to_owned();
        let user_signed = action_kind_user_signed(&kind);
        if user_signed {
            let obj = action
                .as_object_mut()
                .ok_or(ExchangeClientError::Signing("invalid action"))?;
            obj.insert("signatureChainId".into(), json!(self.config.chain_id));
            obj.insert(
                "hyperliquidChain".into(),
                json!(match self.config.network {
                    Network::Mainnet => "Mainnet",
                    Network::Testnet => "Testnet",
                }),
            );
            let key = if matches!(kind.as_str(), "usdSend" | "spotSend" | "withdraw3") {
                "time"
            } else {
                "nonce"
            };
            obj.insert(key.into(), json!(nonce));
        }
        let vault = options.vault_address.as_ref().map(ToString::to_string);
        let digest = if kind == "multiSig" {
            if options.expires_after.is_some() {
                return Err(ExchangeClientError::Signing("multisig expiry is unsupported"));
            }
            let mut body = action.clone();
            body.as_object_mut()
                .ok_or(ExchangeClientError::Signing("invalid multisig action"))?
                .shift_remove("type");
            let hash = signing::action_hash(&body, vault.as_deref(), nonce, None)
                .map_err(ExchangeClientError::Signing)?;
            let envelope = json!({
                "type": "multiSig",
                "hyperliquidChain": match self.config.network { Network::Mainnet => "Mainnet", Network::Testnet => "Testnet" },
                "signatureChainId": self.config.chain_id,
                "nonce": nonce,
                "multiSigActionHash": format!("0x{}", hex::encode(hash)),
            });
            signing::digest(&envelope, self.config.network, vault.as_deref(), nonce, None)
        } else {
            signing::digest(
                &action,
                self.config.network,
                vault.as_deref(),
                nonce,
                options.expires_after,
            )
        }
        .map_err(ExchangeClientError::Signing)?;
        let signature = self
            .signer
            .sign_digest(digest)
            .map_err(ExchangeClientError::Signing)?;
        let raw = RawValue::from_string(serde_json::to_string(&action)?)?;
        Ok(ExchangeRequest {
            action: raw,
            nonce: Nonce(nonce),
            signature,
            vault_address: options.vault_address,
            expires_after: options.expires_after.map(TimestampMs),
        })
    }

    pub async fn execute(
        &self,
        action: ExchangeAction,
        options: RequestOptions,
    ) -> Result<ExchangeResult, ExchangeClientError> {
        let request = self.sign(action, options).await?;
        self.submit_signed(request).await
    }

    pub async fn submit_signed(
        &self,
        request: ExchangeRequest,
    ) -> Result<ExchangeResult, ExchangeClientError> {
        let url = format!(
            "{}{}",
            self.config.base_url.trim_end_matches('/'),
            self.config.path
        );
        let response = self.http.post(url).json(&request).send().await?;
        let status = response.status();
        let body = response.text().await?;
        if !status.is_success() {
            return Err(ExchangeClientError::Http { status, body });
        }
        match serde_json::from_str::<ExchangeResponse>(&body)? {
            ExchangeResponse::Ok(value) => Ok(value),
            ExchangeResponse::Err(message) => Err(ExchangeClientError::Rejected(message)),
        }
    }
}

pub struct ExchangeClientWithOptions {
    client: ExchangeClient,
    options: RequestOptions,
}
impl ExchangeClientWithOptions {
    pub async fn execute(
        &self,
        action: ExchangeAction,
    ) -> Result<ExchangeResult, ExchangeClientError> {
        self.client.execute(action, self.options.clone()).await
    }
}

#[derive(Default)]
pub struct ExchangeClientBuilder {
    config: ClientConfig,
    signer: Option<Arc<dyn Signer>>,
    nonce: Option<Arc<dyn NonceProvider>>,
    no_proxy: bool,
    no_redirects: bool,
}

impl ExchangeClientBuilder {
    pub fn base_url(mut self, value: impl Into<String>) -> Self {
        self.config.base_url = value.into();
        self
    }
    pub fn path(mut self, value: impl Into<String>) -> Self {
        self.config.path = value.into();
        self
    }
    pub fn network(mut self, value: Network) -> Self {
        self.config.network = value;
        self
    }
    pub fn signature_chain_id(mut self, value: impl Into<String>) -> Self {
        self.config.chain_id = value.into();
        self
    }
    pub fn timeout(mut self, value: Duration) -> Self {
        self.config.timeout = value;
        self
    }
    /// 禁用系统代理，默认沿用 reqwest 的代理设置。
    pub fn no_proxy(mut self) -> Self {
        self.no_proxy = true;
        self
    }
    /// 禁止自动跟随 HTTP 重定向，默认沿用 reqwest 的重定向策略。
    pub fn no_redirects(mut self) -> Self {
        self.no_redirects = true;
        self
    }
    pub fn signer(mut self, value: impl Signer + 'static) -> Self {
        self.signer = Some(Arc::new(value));
        self
    }
    pub fn shared_signer(mut self, value: Arc<dyn Signer>) -> Self {
        self.signer = Some(value);
        self
    }
    pub fn nonce_provider(mut self, value: impl NonceProvider + 'static) -> Self {
        self.nonce = Some(Arc::new(value));
        self
    }
    pub fn build(self) -> Result<ExchangeClient, ExchangeClientError> {
        let signer = self
            .signer
            .ok_or_else(|| ExchangeClientError::Configuration("signer is required".into()))?;
        let mut http = reqwest::Client::builder().timeout(self.config.timeout);
        if self.no_proxy {
            http = http.no_proxy();
        }
        if self.no_redirects {
            http = http.redirect(reqwest::redirect::Policy::none());
        }
        Ok(ExchangeClient {
            config: self.config,
            http: http.build()?,
            signer,
            nonce: self
                .nonce
                .unwrap_or_else(|| Arc::new(SharedNonce::default())),
        })
    }
}

fn action_kind_user_signed(kind: &str) -> bool {
    matches!(
        kind,
        "usdSend"
            | "spotSend"
            | "sendAsset"
            | "sendToEvmWithData"
            | "withdraw3"
            | "usdClassTransfer"
            | "cDeposit"
            | "cWithdraw"
            | "tokenDelegate"
            | "approveAgent"
            | "approveBuilderFee"
            | "userDexAbstraction"
            | "userSetAbstraction"
            | "convertToMultiSigUser"
    )
}

impl ExchangeClient {
    pub async fn order(
        &self,
        action: veldra_exchange_protocol::OrderAction,
    ) -> Result<veldra_exchange_protocol::OrderResponse, ExchangeClientError> {
        expect_result(
            self.execute(ExchangeAction::Order(action), RequestOptions::default())
                .await?,
            |v| {
                if let ExchangeResult::Order(x) = v {
                    Some(x)
                } else {
                    None
                }
            },
        )
    }
    pub async fn cancel(
        &self,
        action: veldra_exchange_protocol::CancelAction,
    ) -> Result<veldra_exchange_protocol::CancelResponse, ExchangeClientError> {
        expect_result(
            self.execute(ExchangeAction::Cancel(action), RequestOptions::default())
                .await?,
            |v| {
                if let ExchangeResult::Cancel(x) = v {
                    Some(x)
                } else {
                    None
                }
            },
        )
    }
    pub async fn cancel_by_cloid(
        &self,
        action: veldra_exchange_protocol::CancelByCloidAction,
    ) -> Result<veldra_exchange_protocol::CancelResponse, ExchangeClientError> {
        expect_result(
            self.execute(
                ExchangeAction::CancelByCloid(action),
                RequestOptions::default(),
            )
            .await?,
            |v| {
                if let ExchangeResult::Cancel(x) = v {
                    Some(x)
                } else {
                    None
                }
            },
        )
    }
    pub async fn modify(
        &self,
        action: veldra_exchange_protocol::ModifyAction,
    ) -> Result<veldra_exchange_protocol::OrderResponse, ExchangeClientError> {
        expect_result(
            self.execute(ExchangeAction::Modify(action), RequestOptions::default())
                .await?,
            |v| {
                if let ExchangeResult::Order(x) = v {
                    Some(x)
                } else {
                    None
                }
            },
        )
    }
    pub async fn batch_modify(
        &self,
        action: veldra_exchange_protocol::BatchModifyAction,
    ) -> Result<veldra_exchange_protocol::OrderResponse, ExchangeClientError> {
        expect_result(
            self.execute(
                ExchangeAction::BatchModify(action),
                RequestOptions::default(),
            )
            .await?,
            |v| {
                if let ExchangeResult::Order(x) = v {
                    Some(x)
                } else {
                    None
                }
            },
        )
    }

    pub async fn twap_order(
        &self,
        action: veldra_exchange_protocol::TwapOrderAction,
    ) -> Result<veldra_exchange_protocol::TwapOrderResponse, ExchangeClientError> {
        expect_result(
            self.execute(ExchangeAction::TwapOrder(action), RequestOptions::default())
                .await?,
            |result| match result {
                ExchangeResult::TwapOrder(value) => Some(value),
                _ => None,
            },
        )
    }

    pub async fn twap_cancel(
        &self,
        action: veldra_exchange_protocol::TwapCancelAction,
    ) -> Result<veldra_exchange_protocol::TwapCancelResponse, ExchangeClientError> {
        expect_result(
            self.execute(
                ExchangeAction::TwapCancel(action),
                RequestOptions::default(),
            )
            .await?,
            |result| match result {
                ExchangeResult::TwapCancel(value) => Some(value),
                _ => None,
            },
        )
    }

    pub async fn trailing_stop(
        &self,
        action: veldra_exchange_protocol::TrailingStopAction,
    ) -> Result<veldra_exchange_protocol::TrailingStopResponse, ExchangeClientError> {
        expect_result(
            self.execute(
                ExchangeAction::TrailingStop(action),
                RequestOptions::default(),
            )
            .await?,
            |result| match result {
                ExchangeResult::TrailingStop(value) => Some(value),
                _ => None,
            },
        )
    }

    pub async fn create_sub_account(
        &self,
        action: veldra_exchange_protocol::CreateSubAccountAction,
    ) -> Result<veldra_exchange_protocol::Address, ExchangeClientError> {
        expect_result(
            self.execute(
                ExchangeAction::CreateSubAccount(action),
                RequestOptions::default(),
            )
            .await?,
            |result| match result {
                ExchangeResult::CreateSubAccount(value) => Some(value),
                _ => None,
            },
        )
    }

    pub async fn multi_sig(
        &self,
        action: veldra_exchange_protocol::MultiSigAction,
    ) -> Result<ExchangeResult, ExchangeClientError> {
        self.execute(
            ExchangeAction::MultiSig(Box::new(action)),
            RequestOptions::default(),
        )
        .await
    }
}

macro_rules! exchange_methods {
    ($($name:ident($ty:ty) => $action:expr),* $(,)?) => {$(
        impl ExchangeClient {
            pub async fn $name(&self, value: $ty) -> Result<(), ExchangeClientError> {
                match self.execute($action(value, &self.config), RequestOptions::default()).await? {
                    ExchangeResult::Default => Ok(()),
                    _ => Err(ExchangeClientError::ResponseMismatch),
                }
            }
        }
    )*};
}

fn signed_header(config: &ClientConfig, nonce: u64) -> (String, Network, Nonce) {
    (config.chain_id.clone(), config.network, Nonce(nonce))
}
fn user_signed<T>(value: T, config: &ClientConfig) -> veldra_exchange_protocol::UserSigned<T> {
    let (_, network, nonce) = signed_header(config, 0);
    veldra_exchange_protocol::UserSigned {
        signature_chain_id: veldra_exchange_protocol::SignatureChainId::default(),
        hyperliquid_chain: match network {
            Network::Mainnet => veldra_exchange_protocol::HyperliquidChain::Mainnet,
            Network::Testnet => veldra_exchange_protocol::HyperliquidChain::Testnet,
        },
        nonce,
        command: value,
    }
}
fn timed<T>(value: T, config: &ClientConfig) -> veldra_exchange_protocol::Timed<T> {
    let (_, network, time) = signed_header(config, 0);
    veldra_exchange_protocol::Timed {
        signature_chain_id: veldra_exchange_protocol::SignatureChainId::default(),
        hyperliquid_chain: match network {
            Network::Mainnet => veldra_exchange_protocol::HyperliquidChain::Mainnet,
            Network::Testnet => veldra_exchange_protocol::HyperliquidChain::Testnet,
        },
        time,
        command: value,
    }
}

exchange_methods! {
    schedule_cancel(veldra_exchange_protocol::ScheduleCancelAction) => |v, _| ExchangeAction::ScheduleCancel(v),
    update_leverage(veldra_exchange_protocol::UpdateLeverageAction) => |v, _| ExchangeAction::UpdateLeverage(v),
    update_isolated_margin(veldra_exchange_protocol::UpdateIsolatedMarginAction) => |v, _| ExchangeAction::UpdateIsolatedMargin(v),
    top_up_isolated_only_margin(veldra_exchange_protocol::TopUpIsolatedOnlyMarginAction) => |v, _| ExchangeAction::TopUpIsolatedOnlyMargin(v),
    usd_send(veldra_exchange_protocol::UsdSendAction) => |v, c| ExchangeAction::UsdSend(timed(v,c)),
    spot_send(veldra_exchange_protocol::SpotSendAction) => |v, c| ExchangeAction::SpotSend(timed(v,c)),
    send_asset(veldra_exchange_protocol::SendAssetAction) => |v, c| ExchangeAction::SendAsset(user_signed(v,c)),
    agent_send_asset(veldra_exchange_protocol::AgentSendAssetAction) => |v, _| ExchangeAction::AgentSendAsset(v),
    send_to_evm_with_data(veldra_exchange_protocol::SendToEvmWithDataAction) => |v, c| ExchangeAction::SendToEvmWithData(user_signed(v,c)),
    withdraw3(veldra_exchange_protocol::Withdraw3Action) => |v, c| ExchangeAction::Withdraw3(timed(v,c)),
    usd_class_transfer(veldra_exchange_protocol::UsdClassTransferAction) => |v, c| ExchangeAction::UsdClassTransfer(user_signed(v,c)),
    vault_transfer(veldra_exchange_protocol::VaultTransferAction) => |v, _| ExchangeAction::VaultTransfer(v),
    hip3_liquidator_transfer(veldra_exchange_protocol::Hip3LiquidatorTransferAction) => |v, _| ExchangeAction::Hip3LiquidatorTransfer(v),
    c_deposit(veldra_exchange_protocol::CDepositAction) => |v, c| ExchangeAction::CDeposit(user_signed(v,c)),
    c_deposit2(veldra_exchange_protocol::CDeposit2Action) => |v, _| ExchangeAction::CDeposit2(v),
    c_withdraw(veldra_exchange_protocol::CWithdrawAction) => |v, c| ExchangeAction::CWithdraw(user_signed(v,c)),
    token_delegate(veldra_exchange_protocol::TokenDelegateAction) => |v, c| ExchangeAction::TokenDelegate(user_signed(v,c)),
    claim_rewards(veldra_exchange_protocol::ClaimRewardsAction) => |v, _| ExchangeAction::ClaimRewards(v),
    approve_agent(veldra_exchange_protocol::ApproveAgentAction) => |v, c| ExchangeAction::ApproveAgent(user_signed(v,c)),
    approve_builder_fee(veldra_exchange_protocol::ApproveBuilderFeeAction) => |v, c| ExchangeAction::ApproveBuilderFee(user_signed(v,c)),
    user_dex_abstraction(veldra_exchange_protocol::UserDexAbstractionAction) => |v, c| ExchangeAction::UserDexAbstraction(user_signed(v,c)),
    agent_enable_dex_abstraction(veldra_exchange_protocol::AgentEnableDexAbstractionAction) => |v, _| ExchangeAction::AgentEnableDexAbstraction(v),
    user_set_abstraction(veldra_exchange_protocol::UserSetAbstractionAction) => |v, c| ExchangeAction::UserSetAbstraction(user_signed(v,c)),
    agent_set_abstraction(veldra_exchange_protocol::AgentSetAbstractionAction) => |v, _| ExchangeAction::AgentSetAbstraction(v),
    sub_account_transfer(veldra_exchange_protocol::SubAccountTransferAction) => |v, _| ExchangeAction::SubAccountTransfer(v),
    sub_account_spot_transfer(veldra_exchange_protocol::SubAccountSpotTransferAction) => |v, _| ExchangeAction::SubAccountSpotTransfer(v),
    convert_to_multi_sig_user(veldra_exchange_protocol::ConvertToMultiSigUserAction) => |v, c| ExchangeAction::ConvertToMultiSigUser(user_signed(v,c)),
    noop(veldra_exchange_protocol::NoopAction) => |v, _| ExchangeAction::Noop(v),
    reserve_request_weight(veldra_exchange_protocol::ReserveRequestWeightAction) => |v, _| ExchangeAction::ReserveRequestWeight(v),
    set_referrer(veldra_exchange_protocol::SetReferrerAction) => |v, _| ExchangeAction::SetReferrer(v),
    evm_user_modify(veldra_exchange_protocol::EvmUserModifyAction) => |v, _| ExchangeAction::EvmUserModify(v),
    gossip_priority_bid(veldra_exchange_protocol::GossipPriorityBidAction) => |v, _| ExchangeAction::GossipPriorityBid(v),
    validator_l1_stream(veldra_exchange_protocol::ValidatorL1StreamAction) => |v, _| ExchangeAction::ValidatorL1Stream(v),
    authorize_aqav2_role(veldra_exchange_protocol::AuthorizeAqav2RoleAction) => |v, _| ExchangeAction::AuthorizeAqav2Role(v),
    user_outcome(veldra_exchange_protocol::UserOutcomeAction) => |v, _| ExchangeAction::UserOutcome(v),
    spot_deploy(veldra_exchange_protocol::SpotDeployAction) => |v, _| ExchangeAction::SpotDeploy(v),
    perp_deploy(veldra_exchange_protocol::PerpDeployAction) => |v, _| ExchangeAction::PerpDeploy(v),
    c_signer_action(veldra_exchange_protocol::CSignerAction) => |v, _| ExchangeAction::CSignerAction(v),
    c_validator_action(veldra_exchange_protocol::CValidatorAction) => |v, _| ExchangeAction::CValidatorAction(v),
}

fn expect_result<T>(
    result: ExchangeResult,
    extract: impl FnOnce(ExchangeResult) -> Option<T>,
) -> Result<T, ExchangeClientError> {
    extract(result).ok_or(ExchangeClientError::ResponseMismatch)
}
