use super::ExchangeActionV5::*;
use super::{
    CancelStatusWire, ExchangeActionV5, ExchangeResponseWire as Response, OrderStatusWire,
    TwapCancelStatusWire, TwapOrderStatusWire,
};
pub(super) fn mock_response(action: &ExchangeActionV5) -> Response {
    let missing = "load_state failed: spot order not found";
    let cancel = |count| {
        Response::cancel(vec![
            CancelStatusWire::Error {
                error: missing.into()
            };
            count
        ])
    };
    let modify = |count| {
        Response::order(vec![
            OrderStatusWire::Error {
                error: missing.into()
            };
            count
        ])
    };
    match action {
        Order { orders, .. } => Response::order(vec![
            OrderStatusWire::Error {
                error: "load_state failed: spot order book not found".into()
            };
            orders.len()
        ]),
        BatchModify { modifies } => modify(modifies.len()),
        Modify(_) => modify(1),
        Cancel { cancels } => cancel(cancels.len()),
        CancelByCloid { cancels } => cancel(cancels.len()),
        TwapCancel(_) => Response::twap_cancel(TwapCancelStatusWire::Error {
            error: "TWAP was never placed, already canceled, or filled.".into(),
        }),
        TwapOrder(_) => Response::twap_order(TwapOrderStatusWire::Error {
            error: "Invalid TWAP duration: 1 min(s)".into(),
        }),
        _ => Response::default(),
    }
}
