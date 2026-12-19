#![cfg_attr(
    test,
    allow(
        clippy::disallowed_macros,
        clippy::disallowed_methods,
        clippy::indexing_slicing
    )
)]

//! 本地 testnet 示例。每次只提交一笔订单，查询后保留挂单。
use std::io::Write;
use std::time::Duration;

use rust_decimal::Decimal;
use veldra_sdk::{
    AssetId, Cloid, ExchangeAction, ExchangeClient, FilledOrder, InfoClient, InfoRequest,
    InfoResponse, LimitOrder, LocalSigner, Network, NonceProvider, OrderAction, OrderGrouping,
    OrderRequest, OrderStatus, OrderType, Price, RequestOptions, SharedNonce, Signer, Size,
    TimeInForce,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn parse_positive_decimal(value: &str) -> Result<()> {
    if Decimal::from_str_exact(value)? <= Decimal::ZERO {
        return Err("价格和数量必须大于零".into());
    }
    Ok(())
}

fn build_order_action(buy: bool, price: &str, size: &str, cloid: Cloid) -> Result<ExchangeAction> {
    parse_positive_decimal(price)?;
    parse_positive_decimal(size)?;
    Ok(ExchangeAction::Order(OrderAction {
        orders: vec![OrderRequest {
            asset: AssetId(10000),
            is_buy: buy,
            price: Price(price.to_owned()),
            size: Size(size.to_owned()),
            reduce_only: false,
            order_type: OrderType::Limit(LimitOrder {
                tif: TimeInForce::Gtc,
            }),
            cloid: Some(cloid),
        }],
        grouping: OrderGrouping::Na,
        builder: None,
    }))
}

fn cloid_from_nonce(nonce: u64) -> Cloid {
    let mut bytes = [0_u8; 16];
    bytes[8..].copy_from_slice(&nonce.to_be_bytes());
    Cloid(bytes)
}

fn order_id(status: &OrderStatus) -> Result<u64> {
    match status {
        OrderStatus::Resting(order) => Ok(order.oid.0),
        OrderStatus::Filled(order) => Ok(order.oid.0),
        OrderStatus::Error(error) => {
            let mut message = String::from("下单被拒绝：");
            message.push_str(error);
            Err(message.into())
        }
        OrderStatus::WaitingForTrigger | OrderStatus::WaitingForFill => {
            Err("下单未成功，请查看回执".into())
        }
    }
}

#[allow(
    clippy::disallowed_methods,
    reason = "serde_json::json! expands internal unwrap calls in generated code"
)]
async fn check_order_status(
    client: &InfoClient,
    oid: u64,
    user: veldra_sdk::Address,
) -> Result<veldra_sdk::OrderStatusInfo> {
    let result = client
        .query(InfoRequest::OrderStatus {
            user,
            oid: veldra_sdk::OrderIdOrCloid::Oid(veldra_sdk::OrderId(oid)),
        })
        .await?;
    let InfoResponse::OrderStatus(result) = result else {
        return Err("网关返回了意外的查询结果".into());
    };
    if result.order.as_ref().map(|x| x.order.oid.0) != Some(oid) {
        return Err("未查到已提交订单，请勿重复下单".into());
    }
    Ok(result)
}

fn receipt_order_status(statuses: Vec<OrderStatus>) -> Result<OrderStatus> {
    statuses
        .into_iter()
        .next()
        .ok_or_else(|| "下单回执缺少订单状态".into())
}

fn filled_order(status: &OrderStatus) -> Option<&FilledOrder> {
    match status {
        OrderStatus::Filled(order) => Some(order),
        _ => None,
    }
}

#[tokio::main(flavor = "current_thread")]
#[allow(
    clippy::disallowed_methods,
    reason = "the tokio main macro expands an internal expect call"
)]
async fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let (buy, price, size) = match args.as_slice() {
        [] => (true, "100", "1"),
        [side, p, s] if matches!(side.as_str(), "buy" | "sell") => {
            (side == "buy", p.as_str(), s.as_str())
        }
        _ => return Err("用法 gateway_client [buy|sell 价格 数量]".into()),
    };

    let signer = LocalSigner::from_hex(
        "0x0000000000000000000000000000000000000000000000000000000000000001",
    )?;
    let user = signer.address();
    let nonce = SharedNonce::default().next_nonce();
    let cloid = cloid_from_nonce(nonce);
    let action = build_order_action(buy, price, size, cloid)?;
    let exchange = ExchangeClient::builder()
        .base_url("http://127.0.0.1:39006")
        .network(Network::Testnet)
        .timeout(Duration::from_secs(20))
        .no_proxy()
        .no_redirects()
        .signer(signer)
        .build()?;

    writeln!(
        std::io::stdout(),
        "BTC/USDT {} {size} @ {price}  cloid={cloid}",
        if buy { "买入" } else { "卖出" }
    )?;
    let receipt = exchange
        .execute(
            action,
            RequestOptions {
                nonce: Some(nonce),
                ..Default::default()
            },
        )
        .await?;
    writeln!(std::io::stdout(), "交易回执 {receipt:?}")?;
    let order = match receipt {
        veldra_sdk::ExchangeResult::Order(response) => receipt_order_status(response.statuses)?,
        _ => return Err("网关返回了意外的交易回执".into()),
    };
    let oid = order_id(&order)?;
    if let Some(order) = filled_order(&order) {
        writeln!(
            std::io::stdout(),
            "成交数量 {}，成交均价 {}",
            order.total_sz.0,
            order.avg_px.0
        )?;
    }

    let client = InfoClient::builder()
        .base_url("http://127.0.0.1:39006")
        .no_proxy()
        .no_redirects()
        .timeout(Duration::from_secs(20))
        .build()?;
    let result = check_order_status(&client, oid, user.parse()?).await?;
    let state = result
        .order
        .as_ref()
        .map(|x| x.status.as_str())
        .ok_or("缺少订单状态")?;
    writeln!(std::io::stdout(), "已确认 oid={oid} status={state}")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    const TEST_CLOID: Cloid = Cloid([0x12; 16]);

    #[test]
    fn builds_buy_and_sell_orders_with_requested_fields() {
        for buy in [true, false] {
            let action = build_order_action(buy, "100", "1", TEST_CLOID).expect("valid order");
            let ExchangeAction::Order(action) = action else {
                panic!("expected order action");
            };
            let order = action.orders.first().expect("one order");
            assert_eq!(order.asset, AssetId(10000));
            assert_eq!(order.is_buy, buy);
            assert_eq!(order.price.0, "100");
            assert_eq!(order.size.0, "1");
            assert_eq!(order.cloid, Some(TEST_CLOID));
            assert!(matches!(
                order.order_type,
                OrderType::Limit(LimitOrder {
                    tif: TimeInForce::Gtc
                })
            ));
        }
    }

    #[test]
    fn rejects_non_positive_price_and_size() {
        assert!(build_order_action(true, "0", "1", TEST_CLOID).is_err());
        assert!(build_order_action(true, "-1", "1", TEST_CLOID).is_err());
        assert!(build_order_action(true, "1", "0", TEST_CLOID).is_err());
        assert!(build_order_action(true, "1", "-1", TEST_CLOID).is_err());
    }

    #[test]
    fn nonce_and_cloid_have_identical_bytes() {
        let nonce = 123_u64;
        let cloid = cloid_from_nonce(nonce);
        assert_eq!(&cloid.0[..8], &[0; 8]);
        assert_eq!(&cloid.0[8..], &nonce.to_be_bytes());
    }

    #[tokio::test]
    async fn signed_request_uses_the_cloid_nonce() {
        let nonce = 123_u64;
        let cloid = cloid_from_nonce(nonce);
        let signer = LocalSigner::from_hex(
            "0x0000000000000000000000000000000000000000000000000000000000000001",
        )
        .expect("public test signer key is valid");
        let client = ExchangeClient::builder()
            .signer(signer)
            .build()
            .expect("client configuration is valid");
        let request = client
            .sign(
                build_order_action(true, "100", "1", cloid).expect("valid order"),
                RequestOptions {
                    nonce: Some(nonce),
                    ..Default::default()
                },
            )
            .await
            .expect("order signs");
        let action: Value =
            serde_json::from_str(request.action.get()).expect("signed action is valid JSON");

        assert_eq!(request.nonce.0, nonce);
        assert_eq!(action["orders"][0]["c"], cloid.to_string());
    }

    #[test]
    fn extracts_resting_and_filled_ids_and_reports_rejections() {
        let resting = OrderStatus::Resting(veldra_sdk::RestingOrder {
            oid: veldra_sdk::OrderId(42),
            cloid: Some(TEST_CLOID),
            total_sz: None,
            avg_px: None,
        });
        let filled = OrderStatus::Filled(FilledOrder {
            oid: veldra_sdk::OrderId(43),
            cloid: Some(TEST_CLOID),
            total_sz: Size("1".into()),
            avg_px: Price("100".into()),
        });
        assert_eq!(order_id(&resting).expect("resting order"), 42);
        assert_eq!(order_id(&filled).expect("filled order"), 43);
        assert!(order_id(&OrderStatus::Error("rejected".into())).is_err());
    }

    #[test]
    fn rejects_empty_and_unexpected_receipts() {
        assert!(receipt_order_status(vec![]).is_err());
        assert!(order_id(&OrderStatus::WaitingForFill).is_err());
    }
}
