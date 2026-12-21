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

## Hyperliquid 兼容性门禁

从仓库根目录执行，需 Rust、Git、Python 3.11 或 3.12 和本地回环端口。

```sh
bash scripts/check_veldra_hyperliquid_compatibility.sh
```

首次执行会在 Cargo 目标目录创建 `hl-compat-venv` 并下载依赖。已有独立环境可设置 `HL_COMPAT_VENV` 指向虚拟环境根目录，门禁只读使用该环境。两种运行方式都检查 SDK 版本及 Python 源码摘要。黑盒测试只连接本地临时网关，不需要真实钱包。

门禁逐字节比较 6 条 SDK 签名向量，运行三个 crate 的测试，再通过两个启动器检查实际请求和响应。`tests/sdk_compatibility/contracts.json` 按接口名称记录 49 种交易动作、63 种查询和 28 种订阅。每个名称下的数组按执行顺序保存场景。字段允许扩展，已有字段必须保留。标记 `=ok` 等表示固定枚举值，`decimal` 表示十进制字符串。同构数组验证每个元素，异构数组按位置验证，空样例只验证空数组。

### V2 独立证据与覆盖率

门禁将三个 crate 复制到临时工作区，继承根工作区配置并从 Cargo.lock 裁剪依赖。新增包、版本、来源或校验和会阻止编译。构建和测试使用 `--locked`，无需检出无关的工作区成员。

报告位于 `$CARGO_TARGET_DIR/hyperliquid-compatibility.json`（默认 `target/`），CI 将它作为 artifact 上传。报告中 `local` 统计接口名称，`nested` 记录实际发送的 21 个部署、验证者等子命令，`scenarios` 记录订单、定时取消和多签变体。另有 5 个查询验证空集合与单元素集合。独立证据按以下口径统计，不能把这些数量相加作为接口总数。

|标记|覆盖含义|
|---|---|
|VERIFIED|和公开服务采集的 6 个 Info、4 个 WS 行情及 2 个 WS 控制帧进行结构比较|
|DOCUMENTED|对照官方文档中的挂单、成交、单笔下单错误和撤单成功结构，未向官方提交交易|
|EMPTY_ONLY|已有独立非空元素样例，当前本地只返回空数组|
|UNVERIFIED|其余缺少独立响应验证的接口，仍运行本地回归|

官方样例放在 `tests/official_compatibility/fixtures`。行情记录保留来源、采集时间、请求、状态码和原响应 JSON 摘要，市场列表仅取代表性片段。文档记录使用仓库文档快照路径、提交和时间，request 只标识操作类型。清单 SHA-256 校验整个样例文件。独立比较不读取本地合约，固定频道和枚举，检查数值字符串、必填字段、嵌套类型及双边结构。允许市场数量、时间戳和行情数值变化。

以下可选操作联网采集公开行情，只写新候选目录。审查原始记录、裁剪结果和差异后，再分别更新官方样例和 manifest.json 的文件摘要。常规门禁不执行采集。

```sh
suite=lib/veldra_dex/veldra_api_gateway/tests/official_compatibility
python_bin="${HL_COMPAT_VENV:-${CARGO_TARGET_DIR:-target}/hl-compat-venv}/bin/python"
candidate=$(mktemp -d)
"$python_bin" "$suite/collect.py" "$candidate/raw"
"$python_bin" "$suite/normalize.py" "$candidate/raw" "$candidate/fixtures"
diff -ru "$suite/fixtures" "$candidate/fixtures"
```

### 审查和更新本地基线

固定官方 SDK 0.24.0 标签对应的提交 `2fdb18f9517675ea03695a0962bd19eece9c83f0`。升级时同时审查 requirements、脚本中的版本及源码摘要、协议矩阵和新增测试场景。源码摘要按相对路径排序，对每个 Python 文件依次拼接相对路径、零字节、文件内容、零字节后计算 SHA-256。

在构建网关并准备好对应 SDK 后，可单独生成候选文件。以下命令只创建新文件。

```sh
suite=lib/veldra_dex/veldra_api_gateway/tests/sdk_compatibility
python_bin="${HL_COMPAT_VENV:-${CARGO_TARGET_DIR:-target}/hl-compat-venv}/bin/python"
candidate=$(mktemp -d)
"$python_bin" "$suite/vectors.py" "$candidate/sdk.json"
"$python_bin" "$suite/blackbox.py" --candidate "$candidate/contracts.json"
diff -u "$suite/../../fixtures/exchange/sdk.json" "$candidate/sdk.json"
diff -u "$suite/contracts.json" "$candidate/contracts.json"
```

签名向量来自官方 SDK。响应结构来自本地模拟器，代表已验证场景的回归基线。逐项对照官方接口和 SDK 审查差异，确认后才替换相应文件并重新运行门禁。空样例、模拟受理和未验证行为见[兼容性矩阵](docs/compatibility.md)。替换后端时实现 `ExchangeExecutor`、`InfoProvider` 和 `EventSource`，在启动器注入端点。通用网关只处理路由组合和服务生命周期。

## 协议与网关的职责

Gateway 和 Rust SDK 都依赖 `veldra_exchange_protocol`。协议类型、序列化、Exchange 动作校验和签名算法在该 crate 中维护。Gateway 保留原有 Rust 导出路径，负责 HTTP 接入、验签流程、Info 请求检查、WebSocket 会话和业务分发。详见[网关设计](src/设计.md)。
