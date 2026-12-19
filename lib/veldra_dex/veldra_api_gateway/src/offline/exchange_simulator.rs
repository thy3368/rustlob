#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::disallowed_types,
    reason = "离线协议层使用 JSON 编解码、Tokio 宏与同步内存状态，未进入撮合热路径"
)]
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use serde_json::{Value, json};

use super::ASSETS;
const MISSING: &str = "Order was never placed, already canceled, or filled.";
use crate::application::*;
use crate::endpoint::address;
use crate::{Config, Network};
#[derive(Default)]
pub(super) struct Account {
    pub orders: Vec<Value>,
    pub fills: Vec<Value>,
    pub ledger: Vec<Value>,
    pub stake: u64,
    pub delegated: HashMap<String, u64>,
    pub twaps: Vec<Value>,
    pub multi: Value,
    pub agents: Vec<Value>,
    pub abstraction: Value,
    pub builders: Vec<Value>,
    pub leverage: HashMap<u64, Value>,
    pub subs: Vec<Value>,
    pub scheduled: Option<u64>,
    pub weight: u64,
}
impl Account {
    pub fn expire(&mut self, time: u64) {
        if self.scheduled.is_some_and(|t| t <= time) {
            for row in &mut self.orders {
                if row["status"] == "open" {
                    row["status"] = json!("canceled");
                    row["statusTimestamp"] = json!(self.scheduled)
                }
            }
            self.scheduled = None
        }
    }
    fn find(&self, id: &OrderReference) -> Option<usize> {
        self.orders.iter().position(|row| {
            row["status"] == "open"
                && match id {
                    OrderReference::Oid(id) => row["order"]["oid"] == id.0,
                    OrderReference::Cloid(c) => row["order"]["cloid"] == c.to_string(),
                }
        })
    }
    fn lookup(&self, id: &OrderReference, asset: AssetId) -> Option<usize> {
        self.find(id).filter(|i| {
            ASSETS
                .iter()
                .any(|(n, c, _)| asset.0 == *n && self.orders[*i]["order"]["coin"] == *c)
        })
    }
    fn cancel(&mut self, id: OrderReference, asset: AssetId, t: u64) -> CancelStatus {
        let Some(i) = self.lookup(&id, asset) else {
            return CancelStatus::Error(MISSING.into());
        };
        self.orders[i]["status"] = json!("canceled");
        self.orders[i]["statusTimestamp"] = json!(t);
        CancelStatus::Success
    }
    fn place(&mut self, o: &OrderRequest, id: u64, t: u64, replace: Option<usize>) -> OrderStatus {
        let Some((_, coin, mid)) = ASSETS.iter().find(|x| o.asset.0 == x.0) else {
            return OrderStatus::Error("Invalid asset".into());
        };
        let price = decimal(&o.price.0);
        let size = decimal(&o.size.0);
        if price <= Decimal::ZERO || size <= Decimal::ZERO {
            return OrderStatus::Error("Invalid price or size".into());
        }
        if o.cloid
            .and_then(|c| self.find(&OrderReference::Cloid(c)))
            .is_some_and(|i| Some(i) != replace)
        {
            return OrderStatus::Error("Duplicate cloid".into());
        }
        let buy = o.is_buy;
        let (tif, trigger_px) = match &o.order_type {
            OrderType::Limit(l) => (Some(&l.tif), None),
            OrderType::Trigger(x) => (None, Some(&x.trigger_px.0)),
        };
        let trigger = trigger_px.is_some();
        let cross = !trigger
            && if buy {
                price >= Decimal::from(*mid + 1)
            } else {
                price <= Decimal::from(*mid - 1)
            };
        if (cross && matches!(tif, Some(TimeInForce::Alo)))
            || (!cross && matches!(tif, Some(TimeInForce::Ioc | TimeInForce::FrontendMarket)))
        {
            return OrderStatus::Error("Order could not be placed due to time in force".into());
        }
        if let Some(i) = replace {
            self.orders[i]["status"] = json!("canceled");
            self.orders[i]["statusTimestamp"] = json!(t)
        }
        let side = if buy { "B" } else { "A" };
        let mut order = json!({"coin":coin,"side":side,"limitPx":o.price,"sz":if cross{json!("0")}else{json!(o.size)},"origSz":o.size,"oid":id,"timestamp":t,"cloid":o.cloid,"reduceOnly":o.reduce_only,"isTrigger":trigger,"triggerPx":trigger_px.map(String::as_str).unwrap_or("0"),"triggerCondition":"N/A","children":[],"isPositionTpsl":false,"orderType":if trigger{"Stop Market"}else{"Limit"},"tif":tif});
        if o.cloid.is_none() {
            order.as_object_mut().map(|v| v.shift_remove("cloid"));
        }
        self.orders.push(
            json!({"order":order,"status":if cross{"filled"}else{"open"},"statusTimestamp":t}),
        );
        if cross {
            let px = if buy { mid + 1 } else { mid - 1 }.to_string();
            self.fills.push(json!({"coin":coin,"px":px,"sz":o.size,"side":side,"time":t,"startPosition":"0","dir":if buy{"Open Long"}else{"Open Short"},"closedPnl":"0","hash":format!("0x{id:064x}"),"oid":id,"crossed":true,"fee":"0","tid":id,"feeToken":"USDC"}));
            OrderStatus::Filled(FilledOrder {
                oid: OrderId(id),
                total_sz: o.size.clone(),
                avg_px: Price(px),
                cloid: None,
            })
        } else if trigger {
            OrderStatus::WaitingForTrigger
        } else {
            OrderStatus::Resting(RestingOrder {
                oid: OrderId(id),
                cloid: None,
                avg_px: None,
                total_sz: None,
            })
        }
    }
}
fn decimal(s: &str) -> Decimal {
    Decimal::from_str_exact(s).unwrap_or_default()
}
#[derive(Default)]
pub(super) struct State {
    pub accounts: HashMap<String, Account>,
    pub nonces: HashMap<String, BTreeSet<u64>>,
    next: u64,
}
pub struct OfflineExchange {
    config: Config,
    pub(super) state: Mutex<State>,
}
impl OfflineExchange {
    pub fn load(c: &Config) -> std::io::Result<Arc<Self>> {
        if !c.accounts.iter().all(|s| address(s)) {
            return Err(std::io::Error::other("Invalid VELDRA_ACCOUNTS"));
        }
        Ok(Arc::new(Self {
            config: c.clone(),
            state: Mutex::default(),
        }))
    }
}
impl ExchangeExecutor for OfflineExchange {
    fn network(&self) -> Network {
        self.config.network
    }
    fn execute(
        &self,
        action: ExchangeAction,
        signing: SigningContext,
        nonce: Nonce,
        vault: Option<Address>,
    ) -> Result<ExchangeResult, ExchangeError> {
        let signer = signing.signer.to_string();
        let nonce = nonce.0;
        let t = now();
        if nonce <= t.saturating_sub(172800000) || nonce >= t + 86400000 {
            return Err("Invalid nonce");
        }
        let mut state = self.state.lock().map_err(|_| "Offline state unavailable")?;
        let State {
            accounts,
            nonces,
            next,
        } = &mut *state;
        let agent = accounts
            .iter()
            .find(|(_, v)| {
                v.agents.iter().any(|x| {
                    x["address"] == signer
                        && x["validUntil"].as_u64().is_some_and(|until| until > t)
                })
            })
            .map(|(k, _)| k.clone());
        if agent.is_some() && action.signing_kind() == SigningKind::UserSigned {
            return Err("Agent not authorized");
        }
        let owner = agent.as_ref().unwrap_or(&signer);
        if !self.config.accounts.is_empty() && !self.config.accounts.contains(owner) {
            return Err("User or API Wallet does not exist.");
        }
        if let ExchangeAction::ApproveAgent(UserSigned { command: a, .. }) = &action {
            let addr = a.agent_address.to_string();
            if self.config.accounts.contains(&addr)
                || accounts
                    .iter()
                    .any(|(k, v)| k != owner && v.agents.iter().any(|x| x["address"] == addr))
            {
                return Err("Invalid agent");
            }
        }
        let master = accounts.entry(owner.clone()).or_default();
        if !master.multi.is_null() || !signing.cosigners.is_empty() {
            let members = master.multi["authorizedUsers"]
                .as_array()
                .ok_or("Unauthorized multisig")?;
            if signing.cosigners.len()
                < (master.multi["threshold"]
                    .as_u64()
                    .ok_or("Invalid threshold")? as usize)
                || !signing
                    .cosigners
                    .iter()
                    .all(|s| members.iter().any(|v| v == &s.to_string()))
            {
                return Err("Unauthorized multisig");
            }
        }
        if let ExchangeAction::UserSetAbstraction(UserSigned {
            command: UserSetAbstractionAction { user, .. },
            ..
        })
        | ExchangeAction::UserDexAbstraction(UserSigned {
            command: UserDexAbstractionAction { user, .. },
            ..
        }) = &action
            && user.to_string() != *owner
        {
            return Err("Invalid user");
        }
        if let Some(v) = &vault
            && !master
                .subs
                .iter()
                .any(|s| s["subAccountUser"] == v.to_string())
        {
            return Err("Unauthorized vault");
        }
        let used = nonces.entry(signer.clone()).or_default();
        if (used.len() == 100 && used.first().is_some_and(|n| *n >= nonce)) || !used.insert(nonce) {
            return Err("Invalid nonce: duplicate or too old");
        }
        if used.len() > 100 {
            used.pop_first();
        }
        let user = accounts
            .entry(
                vault
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| owner.clone()),
            )
            .or_default();
        user.expire(t);
        let mut allocate = || {
            *next += 1;
            *next
        };

        let modify =
            |items: Vec<ModifyAction>, user: &mut Account, allocate: &mut dyn FnMut() -> u64| {
                ExchangeResult::Order(OrderResponse {
                    statuses: items
                        .into_iter()
                        .map(|x| {
                            let Some(i) = user.lookup(&x.oid, x.order.asset) else {
                                return OrderStatus::Error(MISSING.into());
                            };
                            user.place(&x.order, allocate(), t, Some(i))
                        })
                        .collect(),
                })
            };
        let mut record = |amount: &Amount, delta: Value| -> Result<(), ExchangeError> {
            if amount
                .0
                .split_whitespace()
                .next()
                .is_none_or(|v| decimal(v) <= Decimal::ZERO)
            {
                return Err("Invalid amount");
            }
            user.ledger
                .push(json!({"time":t,"hash":format!("0x{nonce:064x}"),"delta":delta}));
            Ok(())
        };
        match action {
            ExchangeAction::Order(a) => {
                return Ok(ExchangeResult::Order(OrderResponse {
                    statuses: a
                        .orders
                        .iter()
                        .map(|o| user.place(o, allocate(), t, None))
                        .collect(),
                }));
            }
            ExchangeAction::Modify(a) => return Ok(modify(vec![a], user, &mut allocate)),
            ExchangeAction::BatchModify(a) => return Ok(modify(a.modifies, user, &mut allocate)),
            ExchangeAction::Cancel(a) => {
                return Ok(ExchangeResult::Cancel(CancelResponse {
                    statuses: a
                        .cancels
                        .into_iter()
                        .map(|x| user.cancel(OrderReference::Oid(x.oid), x.asset, t))
                        .collect(),
                }));
            }
            ExchangeAction::CancelByCloid(a) => {
                return Ok(ExchangeResult::Cancel(CancelResponse {
                    statuses: a
                        .cancels
                        .into_iter()
                        .map(|x| user.cancel(OrderReference::Cloid(x.cloid), x.asset, t))
                        .collect(),
                }));
            }
            ExchangeAction::TwapOrder(a) => {
                let id = allocate();
                let w = a.twap;
                let status = if !(5..=1440).contains(&w.minutes)
                    || decimal(&w.size.0) <= Decimal::ZERO
                    || !ASSETS.iter().any(|x| x.0 == w.asset.0)
                {
                    TwapOrderStatus::Error("Invalid TWAP".into())
                } else {
                    user.twaps.push(json!([id, w]));
                    TwapOrderStatus::Running {
                        twap_id: TwapId(id),
                    }
                };
                return Ok(ExchangeResult::TwapOrder(TwapOrderResponse { status }));
            }
            ExchangeAction::TwapCancel(a) => {
                let len = user.twaps.len();
                user.twaps
                    .retain(|x| x[0] != a.twap_id.0 || x[1]["a"] != a.asset.0);
                return Ok(ExchangeResult::TwapCancel(TwapCancelResponse {
                    status: if len == user.twaps.len() {
                        CancelStatus::Error("Unknown TWAP".into())
                    } else {
                        CancelStatus::Success
                    },
                }));
            }
            ExchangeAction::ScheduleCancel(a) => {
                if a.time.is_some_and(|n| n.0 < t + 5000) {
                    return Err("Scheduled cancel must be at least 5 seconds ahead");
                }
                user.scheduled = a.time.map(|n| n.0)
            }
            ExchangeAction::UpdateLeverage(a) => {
                if !(1..=40).contains(&a.leverage) || !ASSETS.iter().any(|x| x.0 == a.asset.0) {
                    return Err("Invalid leverage");
                }
                user.leverage.insert(
                    a.asset.0,
                    json!({"type":if a.is_cross{"cross"}else{"isolated"},"value":a.leverage}),
                );
            }
            ExchangeAction::TrailingStop(a) => {
                let coin = ASSETS
                    .iter()
                    .find(|x| x.0 == a.asset.0)
                    .ok_or("Invalid asset")?
                    .1;
                if decimal(&a.sz.0) <= Decimal::ZERO {
                    return Err("Invalid trailing stop");
                }
                let id = allocate();
                user.orders.push(json!({"order":{"coin":coin,"oid":id,"timestamp":t,"orderType":"Trailing Stop","side":if a.is_buy{"B"}else{"A"},"limitPx":"0","isTrigger":true,"triggerPx":a.activation_px.map(|p|p.0).unwrap_or_else(||"0".into()),"sz":a.sz,"origSz":a.sz,"reduceOnly":a.reduce_only,"children":[],"isPositionTpsl":false,"triggerCondition":"N/A"},"status":"open","statusTimestamp":t}));
                return Ok(ExchangeResult::TrailingStop(TrailingStopResponse {
                    oid: OrderId(id),
                }));
            }

            ExchangeAction::UsdClassTransfer(UserSigned { command: a, .. }) => record(
                &a.amount,
                json!({"type":"accountClassTransfer","usdc":a.amount,"toPerp":a.to_perp}),
            )?,
            ExchangeAction::Withdraw3(Timed { command: a, .. }) => record(
                &a.amount,
                json!({"type":"withdraw","usdc":a.amount,"nonce":nonce,"fee":"0"}),
            )?,
            ExchangeAction::UsdSend(Timed { command: a, .. }) => record(
                &a.amount,
                json!({"type":"internalTransfer","usdc":a.amount,"user":owner,"destination":a.destination,"fee":"0"}),
            )?,
            ExchangeAction::SpotSend(Timed { command: a, .. }) => record(
                &a.amount,
                json!({"type":"send","token":a.token,"amount":a.amount,"user":owner,"destination":a.destination,"sourceDex":null,"destinationDex":null,"fee":"0"}),
            )?,
            ExchangeAction::SendAsset(UserSigned { command: a, .. }) => record(
                &a.amount,
                json!({"type":"send","token":a.token,"amount":a.amount,"user":owner,"destination":a.destination,"sourceDex":a.source_dex,"destinationDex":a.destination_dex,"fee":"0"}),
            )?,
            ExchangeAction::AgentSendAsset(a) => record(
                &a.amount,
                json!({"type":"send","token":a.token,"amount":a.amount,"user":owner,"destination":a.destination,"sourceDex":a.source_dex,"destinationDex":a.destination_dex,"fee":"0"}),
            )?,
            ExchangeAction::SendToEvmWithData(UserSigned { command: a, .. }) => record(
                &a.amount,
                json!({"type":"send","token":a.token,"amount":a.amount,"user":owner,"destination":null,"sourceDex":a.source_dex,"destinationDex":null,"fee":"0"}),
            )?,
            ExchangeAction::CDeposit(UserSigned {
                command: CDepositAction { wei },
                ..
            })
            | ExchangeAction::CDeposit2(CDeposit2Action { wei }) => {
                if wei.0 == 0 {
                    return Err("Invalid amount");
                }
                user.stake = user.stake.checked_add(wei.0).ok_or("Invalid deposit")?
            }
            ExchangeAction::CWithdraw(UserSigned { command: a, .. }) => {
                if a.wei.0 == 0 {
                    return Err("Invalid amount");
                }
                user.stake = user
                    .stake
                    .checked_sub(a.wei.0)
                    .ok_or("Insufficient stake")?
            }
            ExchangeAction::TokenDelegate(UserSigned { command: a, .. }) => {
                let amount = a.wei.0;
                if amount == 0 {
                    return Err("Invalid amount");
                }
                let validator = a.validator.to_string();
                let current = user.delegated.get(&validator).copied().unwrap_or_default();
                let (from, to) = if a.is_undelegate {
                    (current, user.stake)
                } else {
                    (user.stake, current)
                };
                let left = from.checked_sub(amount).ok_or("Insufficient stake")?;
                let total = to.checked_add(amount).ok_or("Invalid delegation")?;
                let (stake, delegated) = if a.is_undelegate {
                    (total, left)
                } else {
                    (left, total)
                };
                user.stake = stake;
                user.delegated.insert(validator, delegated);
            }
            ExchangeAction::UserDexAbstraction(UserSigned { command: a, .. }) => {
                user.abstraction = json!(if a.enabled {
                    "dexAbstraction"
                } else {
                    "disabled"
                })
            }
            ExchangeAction::AgentEnableDexAbstraction(_) => {
                user.abstraction = json!("dexAbstraction")
            }
            ExchangeAction::ApproveAgent(UserSigned { command: a, .. }) => {
                let addr = a.agent_address.to_string();
                if addr == *owner {
                    return Err("Invalid agent");
                }
                user.agents
                    .retain(|x| x["name"].as_str() != a.agent_name.as_deref());
                user.agents
                    .push(json!({"address":addr,"name":a.agent_name,"validUntil":t+15552000000u64}))
            }
            ExchangeAction::ApproveBuilderFee(UserSigned { command: a, .. }) => {
                let fee = a
                    .max_fee_rate
                    .strip_suffix('%')
                    .and_then(|s| Decimal::from_str_exact(s).ok())
                    .filter(|f| (Decimal::ZERO..=Decimal::ONE).contains(f))
                    .ok_or("Invalid fee")?;
                user.builders.retain(|x| x[0] != a.builder.to_string());
                user.builders.push(json!([
                    a.builder,
                    (fee * Decimal::from(1000))
                        .round_dp_with_strategy(
                            0,
                            rust_decimal::RoundingStrategy::MidpointAwayFromZero
                        )
                        .to_u64()
                        .ok_or("Invalid fee")?
                ]))
            }
            ExchangeAction::CreateSubAccount(a) => {
                let addr: Address = format!("0x{:040x}", allocate()).parse()?;
                user.subs
                    .push(json!({"subAccountUser":addr,"master":owner,"name":a.name}));
                return Ok(ExchangeResult::CreateSubAccount(addr));
            }
            ExchangeAction::ConvertToMultiSigUser(UserSigned { command: a, .. }) => {
                let m = a.signers;
                if m.authorized_users.is_empty() && m.threshold == 0 {
                    user.multi = Value::Null
                } else if m.threshold == 0 || m.threshold > m.authorized_users.len() as u64 {
                    return Err("Invalid threshold");
                } else {
                    user.multi = json!(m)
                }
            }
            ExchangeAction::UserSetAbstraction(UserSigned { command: a, .. }) => {
                user.abstraction = json!(a.abstraction)
            }
            ExchangeAction::AgentSetAbstraction(a) => {
                user.abstraction = json!(match a.abstraction {
                    AgentAbstraction::I => "disabled",
                    AgentAbstraction::U => "unifiedAccount",
                    AgentAbstraction::P => "portfolioMargin",
                })
            }
            ExchangeAction::ReserveRequestWeight(a) => {
                user.weight = user.weight.saturating_add(a.weight)
            }
            // 仅校验并消耗 nonce，离线后端没有这些状态迁移。
            ExchangeAction::MultiSig(_) => return Err("MultiSig requires verification"),
            ExchangeAction::Noop(_)
            | ExchangeAction::UpdateIsolatedMargin(_)
            | ExchangeAction::TopUpIsolatedOnlyMargin(_)
            | ExchangeAction::VaultTransfer(_)
            | ExchangeAction::Hip3LiquidatorTransfer(_)
            | ExchangeAction::ClaimRewards(_)
            | ExchangeAction::SubAccountTransfer(_)
            | ExchangeAction::SubAccountSpotTransfer(_)
            | ExchangeAction::SetReferrer(_)
            | ExchangeAction::EvmUserModify(_)
            | ExchangeAction::GossipPriorityBid(_)
            | ExchangeAction::ValidatorL1Stream(_)
            | ExchangeAction::AuthorizeAqav2Role(_)
            | ExchangeAction::UserOutcome(_)
            | ExchangeAction::SpotDeploy(_)
            | ExchangeAction::PerpDeploy(_)
            | ExchangeAction::CSignerAction(_)
            | ExchangeAction::CValidatorAction(_) => {}
        }
        Ok(ExchangeResult::Default)
    }
}
