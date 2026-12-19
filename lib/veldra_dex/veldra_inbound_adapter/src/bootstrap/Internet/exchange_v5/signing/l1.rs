use super::eip712::*;
use super::{ExchangeRequestV5, ExchangeV5Error, Network, action_hash};
pub(super) fn digest(
    request: &ExchangeRequestV5,
    network: Network,
) -> Result<Word, ExchangeV5Error> {
    let source = match network {
        Network::Mainnet => "a",
        Network::Testnet => "b",
    };
    let agent = structure(
        "Agent(string source,bytes32 connectionId)",
        &[hash(source), action_hash::compute(request)?],
    );
    Ok(typed_digest("Exchange", number(1337), agent))
}
