use std::time::Instant;

use super::*;

#[test]
fn concurrent_orders_visible_and_all_nodes_converge() -> crate::Result<()> {
    let transport = InProcessLeaderTransport::default();
    let nodes = cluster::start(network::StubNetwork, transport.clone())?;
    assert_eq!(nodes.len(), 4);
    let backend = HotStuffBackend::new(transport, &nodes, &settings())?;
    let nonce = now();
    tokio::runtime::Runtime::new()?.block_on(async {
        let mut tasks = Vec::new();
        for n in nonce..nonce + 4 {
            let exchange = std::sync::Arc::clone(&backend.exchange);
            tasks.push(tokio::spawn(async move {
                execute(exchange.as_ref(), &order(), n)
            }));
        }
        for task in tasks {
            let r = task.await??;
            let oid = &r["response"]["data"]["statuses"][0]["resting"]["oid"];
            let status = backend
                .info
                .query(&json!({"type":"orderStatus","user":LOCAL,"oid":oid}))?;
            let decoded: veldra_sdk::OrderStatusInfo =
                serde_json::from_str(&serde_json::to_string(&status)?)?;
            let order = decoded.order.ok_or("missing SDK order")?;
            assert_eq!(order.status, "open", "{r}");
            assert_eq!(Some(order.order.oid.0), oid.as_u64());
            assert_eq!(
                order.order.extra.get("orderType").and_then(|v| v.as_str()),
                Some("Limit")
            );
        }
        crate::Result::Ok(())
    })?;
    let expected = backend.info.reader.latest()?;
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        if nodes.iter().all(|node| {
            let bytes = node
                .block_tree_camera()
                .snapshot()
                .committed_app_state(b"spot");
            bytes
                .and_then(|b| example_outbound_adapter::database::decode_build_block_state(&b).ok())
                .as_ref()
                == Some(&*expected.state)
        }) {
            break;
        }
        if Instant::now() > deadline {
            return Err("nodes diverged".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let depth = backend
        .events
        .event(&json!({"type":"l2Book","coin":"@0"}), 0)?;
    assert_eq!(depth["levels"][0][0], json!({"px":"100.25","n":4,"sz":"8"}));
    Ok(())
}
