use super::{
    ExchangeRequestV5, ExchangeResponseWire, ExchangeV5Error, Network, recover_exchange_request,
    translator,
};

// 在 core 接入授权和防重放之前，此服务没有交易执行器。
pub(super) fn simulate(
    request: ExchangeRequestV5,
    network: Network,
) -> Result<ExchangeResponseWire, ExchangeV5Error> {
    let recovered = recover_exchange_request(request, network)?;
    Ok(translator::mock_response(&recovered.request.action))
}
