pub mod frame;
pub mod generated;

use std::str;

use self::generated::{
    MESSAGE_HEADER_LEN, MessageHeader, REQUEST_FIXED_BLOCK_LEN, RequestTemplate, SCHEMA_ID,
    SCHEMA_VERSION,
};
use crate::bootstrap::Internet::exchange_v3::{
    CancelStatusWire, CommonRequestView, DefaultActionView, ExchangeActionVisitor, ExchangeOutcome,
    ExchangeRequestView, ExchangeV2Error, OrderStatusWire, RepeatedActionView, StatusBatch,
    handle_exchange_v2,
};

pub const MAX_FRAME_LEN: usize = 1024 * 1024;
const NONE_U64: u64 = u64::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SbeRequestView<'a> {
    template: RequestTemplate,
    nonce: u64,
    expires_after: Option<u64>,
    signature_v: u64,
    action_count: usize,
    signature_r: &'a str,
    signature_s: &'a str,
    vault_address: Option<&'a str>,
}

impl<'a> SbeRequestView<'a> {
    pub fn decode(input: &'a [u8]) -> Result<Self, ExchangeV2Error> {
        let header =
            MessageHeader::decode(input).ok_or_else(|| malformed("missing message header"))?;
        if header.schema_id != SCHEMA_ID || header.version > SCHEMA_VERSION {
            return Err(malformed("unsupported schema id or version"));
        }
        if header.block_length < REQUEST_FIXED_BLOCK_LEN {
            return Err(malformed("request fixed block is too short"));
        }
        let template = RequestTemplate::try_from(header.template_id)
            .map_err(|()| ExchangeV2Error::UnsupportedSbeTemplate(header.template_id))?;
        let fixed_start = MESSAGE_HEADER_LEN;
        let fixed_end = fixed_start
            .checked_add(usize::from(header.block_length))
            .ok_or_else(|| malformed("fixed block length overflow"))?;
        let fixed = input
            .get(fixed_start..fixed_end)
            .ok_or_else(|| malformed("truncated fixed block"))?;
        let nonce = read_u64(fixed, 0)?;
        let expires_raw = read_u64(fixed, 8)?;
        let signature_v = u64::from(*fixed.get(16).ok_or_else(|| malformed("missing v"))?);
        let action_count_u32 = read_u32(fixed, 17)?;
        let action_count = usize::try_from(action_count_u32)
            .map_err(|_| malformed("action count does not fit usize"))?;
        let has_vault = *fixed
            .get(21)
            .ok_or_else(|| malformed("missing vault presence"))?;

        let mut cursor = fixed_end;
        let signature_r = read_var_str(input, &mut cursor)?;
        let signature_s = read_var_str(input, &mut cursor)?;
        let vault = read_var_str(input, &mut cursor)?;
        let vault_address = match has_vault {
            0 if vault.is_empty() => None,
            1 => Some(vault),
            _ => return Err(malformed("invalid vault presence or payload")),
        };
        if cursor != input.len() {
            return Err(malformed("unexpected trailing action bytes"));
        }

        Ok(Self {
            template,
            nonce,
            expires_after: (expires_raw != NONE_U64).then_some(expires_raw),
            signature_v,
            action_count,
            signature_r,
            signature_s,
            vault_address,
        })
    }

    pub const fn template(&self) -> RequestTemplate {
        self.template
    }

    pub const fn action_count(&self) -> usize {
        self.action_count
    }
}

impl ExchangeRequestView for SbeRequestView<'_> {
    fn common(&self) -> Result<CommonRequestView<'_>, ExchangeV2Error> {
        Ok(CommonRequestView {
            nonce: self.nonce,
            signature_r: self.signature_r,
            signature_s: self.signature_s,
            signature_v: self.signature_v,
            vault_address: self.vault_address,
            expires_after: self.expires_after,
        })
    }

    fn visit<V: ExchangeActionVisitor>(
        &self,
        visitor: &mut V,
    ) -> Result<V::Output, ExchangeV2Error> {
        let default = DefaultActionView;
        let repeated = RepeatedActionView {
            count: self.action_count,
        };
        let output = match self.template {
            RequestTemplate::AgentEnableDexAbstraction => {
                visitor.agent_enable_dex_abstraction(default)
            }
            RequestTemplate::AgentSendAsset => visitor.agent_send_asset(default),
            RequestTemplate::AgentSetAbstraction => visitor.agent_set_abstraction(default),
            RequestTemplate::ApproveAgent => visitor.approve_agent(default),
            RequestTemplate::ApproveBuilderFee => visitor.approve_builder_fee(default),
            RequestTemplate::AuthorizeAqav2Role => visitor.authorize_aqav2_role(default),
            RequestTemplate::BatchModify => visitor.batch_modify(repeated),
            RequestTemplate::CDeposit => visitor.c_deposit(default),
            RequestTemplate::CWithdraw => visitor.c_withdraw(default),
            RequestTemplate::Cancel => visitor.cancel(repeated),
            RequestTemplate::CancelByCloid => visitor.cancel_by_cloid(repeated),
            RequestTemplate::ClaimRewards => visitor.claim_rewards(default),
            RequestTemplate::Hip3LiquidatorTransfer => visitor.hip3_liquidator_transfer(default),
            RequestTemplate::Modify => visitor.modify(default),
            RequestTemplate::Noop => visitor.noop(default),
            RequestTemplate::Order => visitor.order(repeated),
            RequestTemplate::ReserveRequestWeight => visitor.reserve_request_weight(default),
            RequestTemplate::ScheduleCancel => visitor.schedule_cancel(default),
            RequestTemplate::SendAsset => visitor.send_asset(default),
            RequestTemplate::SendToEvmWithData => visitor.send_to_evm_with_data(default),
            RequestTemplate::SpotSend => visitor.spot_send(default),
            RequestTemplate::TokenDelegate => visitor.token_delegate(default),
            RequestTemplate::TopUpIsolatedOnlyMargin => {
                visitor.top_up_isolated_only_margin(default)
            }
            RequestTemplate::TwapCancel => visitor.twap_cancel(default),
            RequestTemplate::TwapOrder => visitor.twap_order(default),
            RequestTemplate::UpdateIsolatedMargin => visitor.update_isolated_margin(default),
            RequestTemplate::UpdateLeverage => visitor.update_leverage(default),
            RequestTemplate::UsdClassTransfer => visitor.usd_class_transfer(default),
            RequestTemplate::UsdSend => visitor.usd_send(default),
            RequestTemplate::UserDexAbstraction => visitor.user_dex_abstraction(default),
            RequestTemplate::UserOutcome => visitor.user_outcome(default),
            RequestTemplate::UserSetAbstraction => visitor.user_set_abstraction(default),
            RequestTemplate::ValidatorL1Stream => visitor.validator_l1_stream(default),
            RequestTemplate::VaultTransfer => visitor.vault_transfer(default),
            RequestTemplate::Withdraw3 => visitor.withdraw3(default),
        };
        Ok(output)
    }
}

pub fn encode_request(
    template: RequestTemplate,
    common: CommonRequestView<'_>,
    action_count: u32,
) -> Result<Vec<u8>, ExchangeV2Error> {
    let mut output = Vec::with_capacity(128);
    MessageHeader {
        block_length: REQUEST_FIXED_BLOCK_LEN,
        template_id: template as u16,
        schema_id: SCHEMA_ID,
        version: SCHEMA_VERSION,
    }
    .encode(&mut output);
    output.extend_from_slice(&common.nonce.to_le_bytes());
    output.extend_from_slice(&common.expires_after.unwrap_or(NONE_U64).to_le_bytes());
    output.push(u8::try_from(common.signature_v).map_err(|_| ExchangeV2Error::InvalidSignature)?);
    output.extend_from_slice(&action_count.to_le_bytes());
    output.push(u8::from(common.vault_address.is_some()));
    write_var_str(&mut output, common.signature_r)?;
    write_var_str(&mut output, common.signature_s)?;
    write_var_str(&mut output, common.vault_address.unwrap_or_default())?;
    Ok(output)
}

pub fn handle_sbe_request(input: &[u8]) -> Result<ExchangeOutcome, ExchangeV2Error> {
    handle_exchange_v2(&SbeRequestView::decode(input)?)
}

pub fn encode_outcome(outcome: &ExchangeOutcome) -> Result<Vec<u8>, ExchangeV2Error> {
    let mut output = Vec::with_capacity(64);
    match outcome {
        ExchangeOutcome::Default => encode_response_header(&mut output, 101),
        ExchangeOutcome::OrderUniformError { count, error } => {
            encode_response_header(&mut output, 102);
            write_group_header(&mut output, 9, *count)?;
            for _ in 0..*count {
                output.push(2);
                output.extend_from_slice(&u64::MAX.to_le_bytes());
                write_var_str(&mut output, "")?;
                write_var_str(&mut output, "")?;
                write_var_str(&mut output, error)?;
            }
        }
        ExchangeOutcome::CancelUniformError { count, error } => {
            encode_response_header(&mut output, 103);
            write_group_header(&mut output, 1, *count)?;
            for _ in 0..*count {
                output.push(1);
                write_var_str(&mut output, error)?;
            }
        }
        ExchangeOutcome::TwapCancelError { error } => {
            encode_response_header(&mut output, 104);
            write_var_str(&mut output, error)?;
        }
        ExchangeOutcome::TwapOrderError { error } => {
            encode_response_header(&mut output, 105);
            write_var_str(&mut output, error)?;
        }
        ExchangeOutcome::Order { statuses } => {
            encode_response_header(&mut output, 102);
            encode_order_statuses(&mut output, statuses)?;
        }
        ExchangeOutcome::Cancel { statuses } => {
            encode_response_header(&mut output, 103);
            encode_cancel_statuses(&mut output, statuses)?;
        }
    }
    Ok(output)
}

fn encode_response_header(output: &mut Vec<u8>, template_id: u16) {
    MessageHeader {
        block_length: 0,
        template_id,
        schema_id: SCHEMA_ID,
        version: SCHEMA_VERSION,
    }
    .encode(output);
}

fn write_group_header(
    output: &mut Vec<u8>,
    block_length: u16,
    count: usize,
) -> Result<(), ExchangeV2Error> {
    output.extend_from_slice(&block_length.to_le_bytes());
    output.extend_from_slice(
        &u32::try_from(count)
            .map_err(|_| malformed("response status count exceeds u32"))?
            .to_le_bytes(),
    );
    Ok(())
}

fn encode_order_statuses(
    output: &mut Vec<u8>,
    statuses: &StatusBatch<OrderStatusWire>,
) -> Result<(), ExchangeV2Error> {
    match statuses {
        StatusBatch::Uniform { count, item } => {
            write_group_header(output, 9, *count)?;
            for _ in 0..*count {
                encode_order_status(output, item)?;
            }
        }
        StatusBatch::Items(items) => {
            write_group_header(output, 9, items.len())?;
            for item in items {
                encode_order_status(output, item)?;
            }
        }
    }
    Ok(())
}

fn encode_order_status(
    output: &mut Vec<u8>,
    status: &OrderStatusWire,
) -> Result<(), ExchangeV2Error> {
    match status {
        OrderStatusWire::Resting { resting } => {
            output.push(0);
            output.extend_from_slice(&resting.oid.to_le_bytes());
            write_var_str(output, "")?;
            write_var_str(output, "")?;
            write_var_str(output, "")?;
        }
        OrderStatusWire::Filled { filled } => {
            output.push(1);
            output.extend_from_slice(&filled.oid.to_le_bytes());
            write_var_str(output, &filled.total_sz)?;
            write_var_str(output, &filled.avg_px)?;
            write_var_str(output, "")?;
        }
        OrderStatusWire::Error { error } => {
            output.push(2);
            output.extend_from_slice(&u64::MAX.to_le_bytes());
            write_var_str(output, "")?;
            write_var_str(output, "")?;
            write_var_str(output, error)?;
        }
    }
    Ok(())
}

fn encode_cancel_statuses(
    output: &mut Vec<u8>,
    statuses: &StatusBatch<CancelStatusWire>,
) -> Result<(), ExchangeV2Error> {
    match statuses {
        StatusBatch::Uniform { count, item } => {
            write_group_header(output, 1, *count)?;
            for _ in 0..*count {
                encode_cancel_status(output, item)?;
            }
        }
        StatusBatch::Items(items) => {
            write_group_header(output, 1, items.len())?;
            for item in items {
                encode_cancel_status(output, item)?;
            }
        }
    }
    Ok(())
}

fn encode_cancel_status(
    output: &mut Vec<u8>,
    status: &CancelStatusWire,
) -> Result<(), ExchangeV2Error> {
    match status {
        CancelStatusWire::Success(value) => {
            output.push(0);
            write_var_str(output, value)?;
        }
        CancelStatusWire::Error { error } => {
            output.push(1);
            write_var_str(output, error)?;
        }
    }
    Ok(())
}

pub fn encode_error_response(error: &ExchangeV2Error) -> Vec<u8> {
    let message = error.to_string();
    let capacity = MESSAGE_HEADER_LEN
        .checked_add(2)
        .and_then(|value| value.checked_add(message.len()))
        .unwrap_or(MESSAGE_HEADER_LEN);
    let mut output = Vec::with_capacity(capacity);
    MessageHeader {
        block_length: 0,
        template_id: 106,
        schema_id: SCHEMA_ID,
        version: SCHEMA_VERSION,
    }
    .encode(&mut output);
    let bytes = message.as_bytes();
    let len = u16::try_from(bytes.len()).unwrap_or(u16::MAX);
    output.extend_from_slice(&len.to_le_bytes());
    if let Some(message_bytes) = bytes.get(..usize::from(len)) {
        output.extend_from_slice(message_bytes);
    }
    output
}

fn read_u32(input: &[u8], offset: usize) -> Result<u32, ExchangeV2Error> {
    let end = offset
        .checked_add(4)
        .ok_or_else(|| malformed("u32 offset overflow"))?;
    let bytes = input
        .get(offset..end)
        .ok_or_else(|| malformed("truncated u32"))?;
    Ok(u32::from_le_bytes(
        bytes.try_into().map_err(|_| malformed("invalid u32"))?,
    ))
}

fn read_u64(input: &[u8], offset: usize) -> Result<u64, ExchangeV2Error> {
    let end = offset
        .checked_add(8)
        .ok_or_else(|| malformed("u64 offset overflow"))?;
    let bytes = input
        .get(offset..end)
        .ok_or_else(|| malformed("truncated u64"))?;
    Ok(u64::from_le_bytes(
        bytes.try_into().map_err(|_| malformed("invalid u64"))?,
    ))
}

fn read_var_str<'a>(input: &'a [u8], cursor: &mut usize) -> Result<&'a str, ExchangeV2Error> {
    let length_end = cursor
        .checked_add(2)
        .ok_or_else(|| malformed("variable-data length offset overflow"))?;
    let len_bytes = input
        .get(*cursor..length_end)
        .ok_or_else(|| malformed("truncated variable-data length"))?;
    let len = usize::from(u16::from_le_bytes(
        len_bytes
            .try_into()
            .map_err(|_| malformed("invalid variable-data length"))?,
    ));
    *cursor = cursor
        .checked_add(2)
        .ok_or_else(|| malformed("variable-data cursor overflow"))?;
    let end = cursor
        .checked_add(len)
        .ok_or_else(|| malformed("variable-data length overflow"))?;
    let bytes = input
        .get(*cursor..end)
        .ok_or_else(|| malformed("truncated variable data"))?;
    *cursor = end;
    str::from_utf8(bytes).map_err(|_| malformed("variable data is not UTF-8"))
}

fn write_var_str(output: &mut Vec<u8>, value: &str) -> Result<(), ExchangeV2Error> {
    let len = u16::try_from(value.len()).map_err(|_| malformed("variable data exceeds u16"))?;
    output.extend_from_slice(&len.to_le_bytes());
    output.extend_from_slice(value.as_bytes());
    Ok(())
}

fn malformed(message: &'static str) -> ExchangeV2Error {
    ExchangeV2Error::MalformedSbe(message.to_owned())
}
