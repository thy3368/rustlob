# HotStuff Demo v3

本 crate 提供统一的四节点 HotStuff 共识网关和 Rust SDK 演示客户端。服务端创建四个等权验证节点、进程内 `StubNetwork` 和现货状态读取器，默认监听 `127.0.0.1:39006`。

首次接入请阅读[兼容 Hyperliquid API 的 HotStuff 现货 DEX](HYPERLIQUID_DEX.md)，从签名下单、订阅盘口到撤单，了解交易回执与已提交快照的关系。

## 启动

```bash
cargo run -p hotstuff_demo_v3
# 等价于 cargo run -p hotstuff_demo_v3 --bin hotstuff_gateway_v3
```

两种命令都启动同一个 `hotstuff_gateway_v3` 服务。网关提供 `POST /exchange`、`POST /info` 和 `WS /ws`，交易、查询和推送共用同一组内存集群状态。

## Rust SDK 客户端

保持网关运行，在另一个终端执行：

```bash
cargo run -p hotstuff_demo_v3 --bin gateway_client
```

客户端会提交一笔 BTC/USDT 限价单，再查询订单状态。服务端退出后，临时密钥、订单和 nonce 都会丢失。

## Python SDK 兼容性

重启网关以获得全新的内存集群。在仓库根目录使用已安装 hyperliquid-python-sdk 和 websocket-client 的环境运行脚本。

```bash
python3 lib/veldra_dex/hotstuff_demo_v3/src/api_server/tests/sdk.py
```

脚本验证签名下单、信息查询、WebSocket 订阅、撤单和余额恢复。完整接口范围见 [API_SERVER.md](API_SERVER.md)，部署边界见 [DEX_DEPLOYMENT.md](DEX_DEPLOYMENT.md)。

## 测试

```bash
cargo test -p hotstuff_demo_v3
```
