# Veldra 离线 API 网关

从仓库根目录任选一个启动器。默认监听 `127.0.0.1:8080`，可用 `VELDRA_GATEWAY_ADDR` 覆盖。

```sh
cargo run -p example_veldra_api_gateway --bin gateway_all
cargo run -p example_veldra_api_gateway --bin gateway_exchange
```

| 入口 | gateway_all | gateway_exchange |
|---|---|---|
| POST /exchange、/exchange-v5 | 交易模拟 | 交易模拟 |
| POST /info、/info-v3 | 查询 | 404 |
| GET /ws | 升级 | 404 |

```sh
curl -sS http://127.0.0.1:8080/info -H 'Content-Type: application/json' -d '{"type":"allMids"}'
```

官方 Python SDK 以本地 URL 构造 `Info` 和 `Exchange` 时使用测试网签名。默认 `VELDRA_NETWORK=testnet`，可改用 `mainnet` 验证主网签名。两个模式都只操作进程内数据。请仅使用测试密钥，避免签署可在真实网络重放的交易。

**账户配置**　可设置 `VELDRA_ACCOUNTS` 为以逗号分隔的主账户地址。省略时，允许任意可恢复的签名地址创建模拟账户。仅靠恢复地址无法判断篡改或跨网 L1 请求是否来自预期用户，要验证这些拒绝路径请指定允许的地址。服务仅供本地联调，不应暴露至公网。重启清空模拟交易与 nonce。

**市场**　BTC、ETH、HYPE/USDC（@0）和 xyz:XYZ 的资产编号依次为 0、1、10000 和 110000。历史行情截止 2026-01-01 00:00 UTC，交易和过期校验使用系统时间。没有主网数据、实际资金结算或撮合引擎。

## 复现

从仓库根目录执行。黑盒测试会启动和关闭两个临时进程，需要回环端口。可用独立 venv 安装固定提交，或使用相同提交的本地 SDK。

```sh
cargo build -p example_veldra_api_gateway --bins
cargo test -p example_veldra_api_gateway
cargo clippy -p example_veldra_api_gateway --all-targets -- -D warnings
python3 -m venv /tmp/veldra-test
/tmp/veldra-test/bin/python -m pip install -r lib/veldra_dex/veldra_api_gateway/tests/sdk_compatibility/requirements.txt
/tmp/veldra-test/bin/python lib/veldra_dex/veldra_api_gateway/tests/sdk_compatibility/vectors.py
/tmp/veldra-test/bin/python lib/veldra_dex/veldra_api_gateway/tests/sdk_compatibility/blackbox.py
```

[兼容性矩阵](docs/compatibility.md) 标明逐项测试、模拟范围与未核实行为。替换后端时实现 `ExchangeExecutor`、`InfoProvider` 和 `EventSource`，在启动器注入端点。通用网关只处理路由组合和服务生命周期。

## 协议与网关的职责

Gateway 和 Rust SDK 都依赖 `veldra_exchange_protocol`。协议类型、序列化、Exchange 动作校验和签名算法在该 crate 中维护。Gateway 保留原有 Rust 导出路径，负责 HTTP 接入、验签流程、Info 请求检查、WebSocket 会话和业务分发。详见[网关设计](src/设计.md)。
