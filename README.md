# Veldra DEX · 高性能去中心化交易所

Veldra DEX 是一个使用 Rust 开发的去中心化交易所（DEX），以中央限价订单簿（CLOB）为核心，面向 Hyperliquid API 兼容性设计。RustLOB 是本项目的仓库名。

项目将订单处理、风控、撮合和结算组织成确定性的交易状态机。验证节点通过 HotStuff BFT 对区块达成共识，客户端可通过 HTTP 和 WebSocket 查询已提交的交易状态。

当前开发重点是现货交易、分布式共识和 API 兼容性。[快速开始](#快速开始)可在本机启动单进程四节点演示，查询 BTC/USDT 订单簿。

## 核心特性

- **低时延撮合**。在内存中维护现货订单簿，按价格和时间优先级撮合限价单。
- **确定性执行**。各验证节点从相同的起始状态出发，按区块内的命令顺序执行风控、撮合与结算。
- **BFT 共识**。网关核对验证节点在相同提交高度的区块哈希和现货状态，发现分歧时停止发布快照。
- **状态重放**。可用相同的初始状态和区块输入重新执行交易，核对订单与余额变化。当前演示仅在内存中保存状态，重启后从创世状态开始。

## Hyperliquid API 兼容性

下表列出本地 HotStuff 共识网关支持的接口。当前现货市场为 BTC/USDT，行情查询使用 `coin="@0"`，交易使用 `asset=10000`。

| 入口 | 当前支持范围 |
| --- | --- |
| `POST /exchange` | 签名限价下单 `order`、按订单号撤单 `cancel`、按客户端订单号撤单 `cancelByCloid` |
| `POST /info` | 市场元数据、订单簿、近期成交、K 线、挂单、订单状态、用户成交和现货余额等 |
| `WS /ws` | 订阅行情、订单更新和用户成交等，通过 `post.action` 和 `post.info` 提交交易与查询请求 |
| 官方 Python SDK | 使用本地脚本验证签名挂单、深度与冻结金额、WebSocket 撤单和余额恢复 |

[协议兼容性矩阵](lib/veldra_dex/veldra_api_gateway/docs/compatibility.md)分别记录了协议类型和离线测试覆盖范围。协议建模表示能解析请求，离线模拟器可返回模拟结果。只有上表中的三种交易动作接入了共识执行。例如，离线模拟器支持 `modify`，共识网关尚未支持改单。

限价单支持 `Gtc`、`Ioc` 和 `Alo`。默认只有一个授权账户，结算拒绝自成交，因此本地演示适合验证挂单和撤单。更多限制、签名配置和超时处理见[共识网关说明](lib/veldra_dex/hotstuff_demo_v3/API_SERVER_V2.md)。

## 系统架构

```mermaid
flowchart TD
    Client[Hyperliquid SDK / 交易客户端]
    Gateway[Veldra API 网关]
    Consensus[HotStuff BFT 验证节点]
    Execution[确定性交易状态机]
    Engine[订单簿 / 撮合 / 结算]
    State[已提交状态 / 内存存储]
    Query[Info / WebSocket]

    Client -->|签名交易| Gateway
    Gateway -->|验签与授权后提交命令| Consensus
    Consensus -->|提议与验证区块| Execution
    Execution --> Engine
    Engine -->|区块提交后| State
    State -->|一致性检查与快照发布| Query
    Client -->|查询与订阅| Query
    Query -->|响应与推送| Client
```

HTTP 和 WebSocket 交易共用验签、授权和 nonce 检查。网关等待查询快照达到交易回执的区块高度后才返回成功。请求超时后，已入队的命令仍可能提交，客户端应先按订单号或客户端订单号查询状态。

## 项目结构

RustLOB 使用 Cargo workspace，DEX 相关代码集中在 [lib/veldra_dex/](lib/veldra_dex/)。

```text
lib/veldra_dex/
├── entity/                  领域实体与交易规则
├── use_case/                业务用例
├── use_case_executor/       现货区块执行器
├── dex_inbound_adapter/     DEX 入口适配
├── veldra_inbound_adapter/  命令、事件与定时任务入口
├── outbound_adapter/        状态存取与外部依赖适配
├── veldra_api_gateway/      HTTP、WebSocket 协议与离线模拟
├── hotstuff_demo_v3/        四验证节点与共识网关
├── hotstuff_use_case_demo/  HotStuff 用例示例
└── raft_use_case_demo/      Raft 用例示例
```

## 快速开始

> 仅供本地测试。默认账户使用公开测试密钥，请勿接入真实资产或对公网开放。停止进程后，订单、余额变更和 nonce 记录都会丢失。

在仓库根目录运行以下命令。使用 rustup 安装 [rust-toolchain.toml](rust-toolchain.toml) 指定的工具链，并准备 C/C++ 编译器和 libclang。确认本地存在以下 Cargo 路径依赖，缺失时需先补齐源码。

- `lib/common/hotstuff_rs/Cargo.toml` 为共识库入口。
- `lib/common/fin_proto_rs/` 下的 `binary-codec` 和 `sse-binary` 供 workspace 成员 `fin_proto_example` 使用，Cargo 加载工作区时需要读取它们的清单。

在第一个终端启动网关，保持进程运行。

```bash
cargo run -p hotstuff_demo_v3 --bin hotstuff_gateway_v3
```

默认监听 `127.0.0.1:39006`。在第二个终端查询现货订单簿，无需签名。

```bash
curl -sS http://127.0.0.1:39006/info \
  -H 'Content-Type: application/json' \
  -d '{"type":"l2Book","coin":"@0"}'
```

响应中 `coin` 为 `@0`，`levels` 依次包含买盘和卖盘。刚启动时没有挂单，返回 `"levels":[[],[]]`。

### 用 Python SDK 验证交易

保持默认网关运行，在尚未挂单的初始状态下执行[兼容性脚本](lib/veldra_dex/hotstuff_demo_v3/src/api_server_v2/tests/sdk.py)。在已激活的 Python 虚拟环境中运行以下命令。

```bash
python3 -m pip install hyperliquid-python-sdk==0.24.0 websocket-client
python3 lib/veldra_dex/hotstuff_demo_v3/src/api_server_v2/tests/sdk.py
```

脚本会向本地网关提交测试订单并撤单。验证结束后，在第一个终端按 `Ctrl+C` 停止网关。

## 路线图

| 方向 | 当前实现 | 后续计划 |
| --- | --- | --- |
| 现货 | BTC/USDT 限价单、撤单和账户查询 | 扩展交易对和订单类型 |
| 共识 | 单进程四验证节点 | 多机部署与故障恢复验证 |
| 持久化 | 演示网关使用内存状态 | 持久化已提交状态并验证重启恢复 |
| 永续合约 | 共识网关仅执行现货交易 | 接入永续合约撮合、保证金与清算 |

## 开发指南

遵循[工程规范](AGENTS.md)，将业务规则放在领域实体与用例中，协议转换和存储实现放在适配器中。修改交易行为时，请补充正常执行、拒绝、幂等和重放测试。

启用仓库的版本化 Git hook，并运行共识网关所在包的测试。

```bash
git config core.hooksPath .githooks
cargo test -p hotstuff_demo_v3
```

提交前按[质量门控](QUALITY_GATES.md)完成相关检查。提交 Pull Request 时说明行为变化、兼容性影响和测试结果。接口变更请同步更新兼容性矩阵和网关说明。
