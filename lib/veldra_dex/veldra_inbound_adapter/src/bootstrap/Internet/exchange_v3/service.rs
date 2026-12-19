use super::{CancelStatusWire, ExchangeV2Error, OrderStatusWire};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommonRequestView<'a> {
    pub nonce: u64,
    pub signature_r: &'a str,
    pub signature_s: &'a str,
    pub signature_v: u64,
    pub vault_address: Option<&'a str>,
    pub expires_after: Option<u64>,
}

impl CommonRequestView<'_> {
    pub fn validate(self) -> Result<(), ExchangeV2Error> {
        if self.nonce == 0 {
            return Err(ExchangeV2Error::InvalidNonce);
        }
        if self.expires_after == Some(0) {
            return Err(ExchangeV2Error::InvalidExpiresAfter);
        }
        if !hex_with_len(self.signature_r, 64)
            || !hex_with_len(self.signature_s, 64)
            || self.signature_v > 255
        {
            return Err(ExchangeV2Error::InvalidSignature);
        }
        if self
            .vault_address
            .is_some_and(|value| !hex_with_len(value, 40))
        {
            return Err(ExchangeV2Error::InvalidVaultAddress);
        }
        Ok(())
    }
}

fn hex_with_len(value: &str, len: usize) -> bool {
    value
        .strip_prefix("0x")
        .is_some_and(|hex| hex.len() == len && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DefaultActionView;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RepeatedActionView {
    pub count: usize,
}

pub trait ExchangeActionVisitor {
    type Output;

    fn agent_enable_dex_abstraction(&mut self, action: DefaultActionView) -> Self::Output;
    fn agent_send_asset(&mut self, action: DefaultActionView) -> Self::Output;
    fn agent_set_abstraction(&mut self, action: DefaultActionView) -> Self::Output;
    fn approve_agent(&mut self, action: DefaultActionView) -> Self::Output;
    fn approve_builder_fee(&mut self, action: DefaultActionView) -> Self::Output;
    fn authorize_aqav2_role(&mut self, action: DefaultActionView) -> Self::Output;
    fn batch_modify(&mut self, action: RepeatedActionView) -> Self::Output;
    fn c_deposit(&mut self, action: DefaultActionView) -> Self::Output;
    fn c_withdraw(&mut self, action: DefaultActionView) -> Self::Output;
    fn cancel(&mut self, action: RepeatedActionView) -> Self::Output;
    fn cancel_by_cloid(&mut self, action: RepeatedActionView) -> Self::Output;
    fn claim_rewards(&mut self, action: DefaultActionView) -> Self::Output;
    fn hip3_liquidator_transfer(&mut self, action: DefaultActionView) -> Self::Output;
    fn modify(&mut self, action: DefaultActionView) -> Self::Output;
    fn noop(&mut self, action: DefaultActionView) -> Self::Output;
    fn order(&mut self, action: RepeatedActionView) -> Self::Output;
    fn reserve_request_weight(&mut self, action: DefaultActionView) -> Self::Output;
    fn schedule_cancel(&mut self, action: DefaultActionView) -> Self::Output;
    fn send_asset(&mut self, action: DefaultActionView) -> Self::Output;
    fn send_to_evm_with_data(&mut self, action: DefaultActionView) -> Self::Output;
    fn spot_send(&mut self, action: DefaultActionView) -> Self::Output;
    fn token_delegate(&mut self, action: DefaultActionView) -> Self::Output;
    fn top_up_isolated_only_margin(&mut self, action: DefaultActionView) -> Self::Output;
    fn twap_cancel(&mut self, action: DefaultActionView) -> Self::Output;
    fn twap_order(&mut self, action: DefaultActionView) -> Self::Output;
    fn update_isolated_margin(&mut self, action: DefaultActionView) -> Self::Output;
    fn update_leverage(&mut self, action: DefaultActionView) -> Self::Output;
    fn usd_class_transfer(&mut self, action: DefaultActionView) -> Self::Output;
    fn usd_send(&mut self, action: DefaultActionView) -> Self::Output;
    fn user_dex_abstraction(&mut self, action: DefaultActionView) -> Self::Output;
    fn user_outcome(&mut self, action: DefaultActionView) -> Self::Output;
    fn user_set_abstraction(&mut self, action: DefaultActionView) -> Self::Output;
    fn validator_l1_stream(&mut self, action: DefaultActionView) -> Self::Output;
    fn vault_transfer(&mut self, action: DefaultActionView) -> Self::Output;
    fn withdraw3(&mut self, action: DefaultActionView) -> Self::Output;
}

pub trait ExchangeRequestView {
    fn common(&self) -> Result<CommonRequestView<'_>, ExchangeV2Error>;

    fn visit<V: ExchangeActionVisitor>(
        &self,
        visitor: &mut V,
    ) -> Result<V::Output, ExchangeV2Error>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusBatch<T> {
    Uniform { count: usize, item: T },
    Items(Vec<T>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExchangeOutcome {
    OrderUniformError {
        count: usize,
        error: &'static str,
    },
    CancelUniformError {
        count: usize,
        error: &'static str,
    },
    Default,
    TwapCancelError {
        error: &'static str,
    },
    TwapOrderError {
        error: &'static str,
    },
    Order {
        statuses: StatusBatch<OrderStatusWire>,
    },
    Cancel {
        statuses: StatusBatch<CancelStatusWire>,
    },
}

pub fn handle_exchange_v2<R: ExchangeRequestView>(
    request: &R,
) -> Result<ExchangeOutcome, ExchangeV2Error> {
    request.common()?.validate()?;
    request.visit(&mut StubExchangeHandler)
}

struct StubExchangeHandler;

macro_rules! default_visitors {
    ($($name:ident),+ $(,)?) => {
        $(
            fn $name(&mut self, _action: DefaultActionView) -> Self::Output {
                ExchangeOutcome::Default
            }
        )+
    };
}

impl ExchangeActionVisitor for StubExchangeHandler {
    type Output = ExchangeOutcome;

    default_visitors!(
        agent_enable_dex_abstraction,
        agent_send_asset,
        agent_set_abstraction,
        approve_agent,
        approve_builder_fee,
        authorize_aqav2_role,
        c_deposit,
        c_withdraw,
        claim_rewards,
        hip3_liquidator_transfer,
        noop,
        reserve_request_weight,
        schedule_cancel,
        send_asset,
        send_to_evm_with_data,
        spot_send,
        token_delegate,
        top_up_isolated_only_margin,
        update_isolated_margin,
        update_leverage,
        usd_class_transfer,
        usd_send,
        user_dex_abstraction,
        user_outcome,
        user_set_abstraction,
        validator_l1_stream,
        vault_transfer,
        withdraw3,
    );

    fn batch_modify(&mut self, action: RepeatedActionView) -> Self::Output {
        ExchangeOutcome::OrderUniformError {
            count: action.count,
            error: "load_state failed: spot order not found",
        }
    }

    fn cancel(&mut self, action: RepeatedActionView) -> Self::Output {
        ExchangeOutcome::CancelUniformError {
            count: action.count,
            error: "load_state failed: spot order not found",
        }
    }

    fn cancel_by_cloid(&mut self, action: RepeatedActionView) -> Self::Output {
        self.cancel(action)
    }

    fn modify(&mut self, _action: DefaultActionView) -> Self::Output {
        ExchangeOutcome::OrderUniformError {
            count: 1,
            error: "load_state failed: spot order not found",
        }
    }

    fn order(&mut self, action: RepeatedActionView) -> Self::Output {
        ExchangeOutcome::OrderUniformError {
            count: action.count,
            error: "load_state failed: spot order book not found",
        }
    }

    fn twap_cancel(&mut self, _action: DefaultActionView) -> Self::Output {
        ExchangeOutcome::TwapCancelError {
            error: "TWAP was never placed, already canceled, or filled.",
        }
    }

    fn twap_order(&mut self, _action: DefaultActionView) -> Self::Output {
        ExchangeOutcome::TwapOrderError {
            error: "Invalid TWAP duration: 1 min(s)",
        }
    }
}
