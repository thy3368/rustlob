use super::eip712::*;
use super::{ExchangeActionV5 as Action, ExchangeRequestV5, ExchangeV5Error, Network};

pub(super) fn digest(
    request: &ExchangeRequestV5,
    network: Network,
) -> Result<Word, ExchangeV5Error> {
    // 这两个外层字段不在用户签名内，禁止附带。
    if request.vault_address.is_some() || request.expires_after.is_some() {
        return Err(ExchangeV5Error::InvalidPayload);
    }
    let (chain, chain_id, nonce, body) = match &request.action {
        Action::UsdSend {
            hyperliquid_chain,
            signature_chain_id,
            destination,
            amount,
            time,
        } => (
            hyperliquid_chain,
            signature_chain_id,
            *time,
            structure(
                "HyperliquidTransaction:UsdSend(string hyperliquidChain,string destination,string amount,uint64 time)",
                &[
                    hash(hyperliquid_chain),
                    hash(destination),
                    hash(amount),
                    number(*time),
                ],
            ),
        ),
        Action::Withdraw3 {
            hyperliquid_chain,
            signature_chain_id,
            destination,
            amount,
            time,
        } => (
            hyperliquid_chain,
            signature_chain_id,
            *time,
            structure(
                "HyperliquidTransaction:Withdraw(string hyperliquidChain,string destination,string amount,uint64 time)",
                &[
                    hash(hyperliquid_chain),
                    hash(destination),
                    hash(amount),
                    number(*time),
                ],
            ),
        ),
        Action::SpotSend {
            hyperliquid_chain,
            signature_chain_id,
            destination,
            token,
            amount,
            time,
        } => (
            hyperliquid_chain,
            signature_chain_id,
            *time,
            structure(
                "HyperliquidTransaction:SpotSend(string hyperliquidChain,string destination,string token,string amount,uint64 time)",
                &[
                    hash(hyperliquid_chain),
                    hash(destination),
                    hash(token),
                    hash(amount),
                    number(*time),
                ],
            ),
        ),
        Action::UsdClassTransfer {
            hyperliquid_chain,
            signature_chain_id,
            amount,
            to_perp,
            nonce,
        } => (
            hyperliquid_chain,
            signature_chain_id,
            *nonce,
            structure(
                "HyperliquidTransaction:UsdClassTransfer(string hyperliquidChain,string amount,bool toPerp,uint64 nonce)",
                &[
                    hash(hyperliquid_chain),
                    hash(amount),
                    number(u64::from(*to_perp)),
                    number(*nonce),
                ],
            ),
        ),
        Action::SendAsset {
            hyperliquid_chain,
            signature_chain_id,
            destination,
            source_dex,
            destination_dex,
            token,
            amount,
            from_sub_account,
            nonce,
        } => (
            hyperliquid_chain,
            signature_chain_id,
            *nonce,
            structure(
                "HyperliquidTransaction:SendAsset(string hyperliquidChain,string destination,string sourceDex,string destinationDex,string token,string amount,string fromSubAccount,uint64 nonce)",
                &[
                    hash(hyperliquid_chain),
                    hash(destination),
                    hash(source_dex),
                    hash(destination_dex),
                    hash(token),
                    hash(amount),
                    hash(from_sub_account),
                    number(*nonce),
                ],
            ),
        ),
        Action::ApproveAgent {
            hyperliquid_chain,
            signature_chain_id,
            agent_address,
            agent_name,
            nonce,
        } => (
            hyperliquid_chain,
            signature_chain_id,
            *nonce,
            structure(
                "HyperliquidTransaction:ApproveAgent(string hyperliquidChain,address agentAddress,string agentName,uint64 nonce)",
                &[
                    hash(hyperliquid_chain),
                    address(agent_address)?,
                    hash(agent_name.as_deref().unwrap_or_default()),
                    number(*nonce),
                ],
            ),
        ),
        Action::ApproveBuilderFee {
            hyperliquid_chain,
            signature_chain_id,
            max_fee_rate,
            builder,
            nonce,
        } => (
            hyperliquid_chain,
            signature_chain_id,
            *nonce,
            structure(
                "HyperliquidTransaction:ApproveBuilderFee(string hyperliquidChain,string maxFeeRate,address builder,uint64 nonce)",
                &[
                    hash(hyperliquid_chain),
                    hash(max_fee_rate),
                    address(builder)?,
                    number(*nonce),
                ],
            ),
        ),
        Action::TokenDelegate {
            hyperliquid_chain,
            signature_chain_id,
            validator,
            wei,
            is_undelegate,
            nonce,
        } => (
            hyperliquid_chain,
            signature_chain_id,
            *nonce,
            structure(
                "HyperliquidTransaction:TokenDelegate(string hyperliquidChain,address validator,uint64 wei,bool isUndelegate,uint64 nonce)",
                &[
                    hash(hyperliquid_chain),
                    address(validator)?,
                    number(*wei),
                    number(u64::from(*is_undelegate)),
                    number(*nonce),
                ],
            ),
        ),
        Action::UserDexAbstraction {
            hyperliquid_chain,
            signature_chain_id,
            user,
            enabled,
            nonce,
        } => (
            hyperliquid_chain,
            signature_chain_id,
            *nonce,
            structure(
                "HyperliquidTransaction:UserDexAbstraction(string hyperliquidChain,address user,bool enabled,uint64 nonce)",
                &[
                    hash(hyperliquid_chain),
                    address(user)?,
                    number(u64::from(*enabled)),
                    number(*nonce),
                ],
            ),
        ),
        Action::UserSetAbstraction {
            hyperliquid_chain,
            signature_chain_id,
            user,
            abstraction,
            nonce,
        } => (
            hyperliquid_chain,
            signature_chain_id,
            *nonce,
            structure(
                "HyperliquidTransaction:UserSetAbstraction(string hyperliquidChain,address user,string abstraction,uint64 nonce)",
                &[
                    hash(hyperliquid_chain),
                    address(user)?,
                    hash(abstraction),
                    number(*nonce),
                ],
            ),
        ),
        _ => return Err(ExchangeV5Error::InvalidPayload),
    };
    if nonce != request.nonce {
        return Err(ExchangeV5Error::InvalidNonce);
    }
    if chain != network.label() {
        return Err(ExchangeV5Error::InvalidPayload);
    }
    Ok(typed_digest(
        "HyperliquidSignTransaction",
        hex_word(chain_id).ok_or(ExchangeV5Error::InvalidPayload)?,
        body,
    ))
}
