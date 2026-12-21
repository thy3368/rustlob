# HotStuff V3 共识网关

完整的下单、订阅和撤单示例见 [HotStuff 现货 DEX 接入指南](HYPERLIQUID_DEX.md)。

从工作区根目录启动独立的四节点内存集群。

```bash
cargo run -p hotstuff_demo_v3 --bin hotstuff_gateway_v3
```

默认监听 `127.0.0.1:39006`。`cargo run -p hotstuff_demo_v3` 和 `cargo run -p hotstuff_demo_v3 --bin hotstuff_gateway_v3` 启动同一个网关目标，重启会丢失订单和 nonce 记录。

| 环境变量 | 默认值与用途 |
| --- | --- |
| VELDRA_GATEWAY_ADDR | 127.0.0.1:39006 |
| VELDRA_NETWORK | testnet，决定签名域 |
| VELDRA_ACCOUNTS | 唯一授权地址，映射到 buyer。多地址或格式错误会终止启动 |

默认测试地址为 `0x7e5f4552091a69125d5dfcb7b8c2659029395bdf`，对应公开测试私钥整数 1（大端 32 字节）。仅供本机演示，任何人都能使用该密钥签名。请勿存入真实资产或对公网开放。

## 接口

- POST /exchange 和 /exchange-v5 接受签名的 order、cancel、cancelByCloid。BTC/USDT 对应 @0，asset 为 10000。只支持独立 Gtc、Ioc、Alo 限价单。批次按输入顺序返回逐项状态，可能部分成功。部分成交后继续挂单返回 resting 并附带 totalSz、avgPx，IOC 部分成交后撤余单返回 filled 和实际成交量。
- POST /info 和 /info-v3 提供 spotMeta、spotMetaAndAssetCtxs、meta、allMids、l2Book、recentTrades、candleSnapshot、openOrders、frontendOpenOrders、historicalOrders、orderStatus、userFills、userFillsByTime、spotClearinghouseState 和 userFees。余额可用量为 total 减 hold。未映射地址没有订单、余额或成交。无双边报价时使用最近成交价，两者都没有时 allMids 为空。
- WS /ws 支持 post.action、post.info 及 allMids、l2Book、bbo、trades、candle、openOrders、orderUpdates、userFills、userEvents、spotState、activeAssetCtx。spotState 需传 isPortfolioMargin=false。首帧后按网关每秒调度发送快照，订单变化和用户成交由网关逐订阅去重。公开成交按连接任务和订阅记录下一成交 ID。没有新成交时返回空数组。两个调度周期之间可能发生多次变化，只能看到最新订单状态。
- 暂不支持压缩增量、深度分组、按时间合并成交、组合订单或其他交易动作。手续费和市场上下文只包含能从现货状态计算的字段。没有外部价格、链上交易哈希或永续市场。

```bash
curl -sS http://127.0.0.1:39006/info -H 'Content-Type: application/json' -d '{"type":"l2Book","coin":"@0"}'
```

## 提交语义

HTTP 和 WS 共用验签、授权和 nonce 集合。使用毫秒 nonce，保留最大的 100 个，时间窗口为过去两天到未来一天。请求 ID 由签名地址、nonce 和批内下标生成，OID 为 nonce × 1000 加从零开始的下标。最多同时处理 16 个交易请求，每批最多 1000 项。

每 20 毫秒从四个验证器读取已提交区块和 spot 状态，释放锁后解码。相同高度出现不同哈希或状态时停止发布并报错。交易成功前等待查询快照达到回执高度。提交超时为 15 秒，已入队命令仍有可能提交。超时后请按 Cloid 或 OID 查询，服务不会自动重发。

创世账户有 10 BTC 和 100000 USDT。结算拒绝自成交。默认集群只有 buyer，因此成交分支在测试中通过额外 maker 和真实区块执行器验证。时间字段沿用验证器的逻辑时间，按相同刻度过滤和聚合 K 线，不能直接对照现实日期。

## 验证

```bash
cargo test -p hotstuff_demo_v3
# 另起终端，使用已安装 hyperliquid-python-sdk 和 websocket-client 的环境，连接刚启动的默认网关
python3 lib/veldra_dex/hotstuff_demo_v3/src/api_server/tests/sdk.py
```

脚本通过 SDK 初始化和订阅订单，以 HTTP 签名挂单，核对深度和冻结金额，使用 WS Post 查询、撤单，检查跨协议重放被拒绝及余额恢复。
