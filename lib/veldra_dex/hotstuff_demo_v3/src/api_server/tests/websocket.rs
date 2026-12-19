use super::*;
#[test]
fn timeout_leaves_one_pending_and_no_visible_order() -> crate::Result<()> {
    let nodes = cluster::start(network::StubNetwork, InProcessLeaderTransport::default())?;
    // 未连接 Leader 的队列可以确定性地模拟提交超时。
    let isolated = InProcessLeaderTransport::default();
    let mut c = settings();
    c.timeout = Duration::from_millis(50);
    let backend = HotStuffBackend::new(isolated.clone(), &nodes, &c)?;
    tokio::runtime::Runtime::new()?.block_on(async {
        let n = now();
        assert!(
            matches!(execute(backend.exchange.as_ref(), &order(), n),Err(e) if e.contains("timeout"))
        );
        assert!(execute(backend.exchange.as_ref(), &order(), n).is_err());
        assert_eq!(isolated.pending_count().await, 1);
        let q = json!({"type":"openOrders","user":LOCAL});
        assert_eq!(backend.info.query(&q)?, json!([]));
        assert_eq!(backend.events.event(&q, 0)?["orders"], json!([]));
        assert!(
            backend
                .events
                .event(&json!({"type":"l2","c":"@0"}), 0)
                .is_err()
        );
        assert_eq!(
            backend
                .info
                .query(&json!({"type":"userFees","user":LOCAL}))?["userSpotCrossRate"],
            "0.001"
        );
        assert!(
            backend
                .info
                .query(&json!({"type":"clearinghouseState","user":LOCAL}))
                .is_err()
        );
        Ok(())
    })
}
