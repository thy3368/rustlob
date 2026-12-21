# 兼容 Hyperliquid API 的 HotStuff 现货 DEX

## 1. 项目概述

`hotstuff_gateway_v3` 让交易客户端用 Hyperliquid 的签名和消息格式访问本地四节点 HotStuff 集群。可以用同一笔 BTC/USDT 挂单验证三件事：签名交易进入共识，提交后能立即查到订单，随后盘口和余额推送反映这笔变更。首次接入可直接从第 7 节开始。

兼容范围限于第 6 节列出的现货功能。数据来自本地创世账户和本地订单簿，与 Hyperliquid 公网账户、流动性和资产无关。通用网关的离线模拟器支持的其他动作不能据此推定为共识后端已支持。

## 2. 整体架构

```mermaid
flowchart TB
    PY[Hyperliquid Python SDK] --> G
    RS[Veldra Rust SDK] --> G
    C[HTTP / WebSocket 客户端] --> G
    subgraph G[Veldra API Gateway]
        EX[Exchange V5]
        INFO[Info V3]
        WS[WebSocket V2]
    end
    WS -->|post.action| EX
    WS -->|post.info| INFO
    EX --> E[HotStuffExchangeExecutor]
    E --> Q[InProcessLeaderTransport]
    Q -->|按 view 拉取| L
    subgraph H[四节点 HotStuff 集群]
        L[当前 Leader] <-->|StubNetwork| V[其他验证节点]
        L --> S[各节点独立执行现货撮合与结算]
        V --> S
        S --> D[(每个节点各自的内存 Store)]
    end
    D -->|提交事件与回执| Q
    Q -->|回执高度| E
    D --> R[CommittedStateReader]
    R -->|等待高度可见| E
    R --> P[HotStuffInfoProvider]
    P --> INFO
    P --> F[HotStuffEventsSource]
    F -->|订阅数据| WS
```

[HotStuffBackend](src/api_server/backend.rs) 组装交易、查询和推送组件。交易执行器与查询服务共享同一条已提交快照流，事件源复用查询服务。每个验证节点从自己的父状态执行同一组命令，图中的撮合步骤在各节点分别运行。

## 3. API 网关设计

- [Exchange V5](../veldra_api_gateway/src/endpoint/exchange_v5/mod.rs) 解析并校验动作，按配置的网络验证签名，再将签名者交给执行器。执行器最多同时处理 16 个交易请求。
- [授权与防重放](src/api_server/exchange/authorization.rs) 只接受映射到 `buyer` 的签名者，拒绝 vault 和联署。HTTP 和 WS 共用 nonce 集合。毫秒 nonce 必须严格晚于当前时间前两天、早于当前时间后一天。集合保留最大的 100 个值，满后新值必须大于集合最小值且未使用过。并发客户端应协调分配 nonce。
- [Info V3](src/api_server/info/provider.rs) 每次查询读取一份快照。未映射地址查不到 buyer 的订单、成交或余额。可用余额为 `total - hold`。
- [WS V2](../veldra_api_gateway/src/endpoint/ws_v2/) 将 `method=post` 的 `request.type=action` 或 `info` 分发到对应入口。订阅使用 `method=subscribe`，由事件源生成数据。

## 4. DEX 交易执行

### 下单

[命令映射器](src/api_server/exchange/command_mapper.rs) 把资产、方向、正数价格和数量、有效期及可选 Cloid 转为现货命令。每项的内部请求 ID 为 `签名地址-nonce-批内下标`，下单 OID 为 `nonce × 1000 + 批内下标`，下标从 0 开始。客户端可在发送前保存自定义订单号 Cloid，便于回执丢失时查单。

```mermaid
sequenceDiagram
    participant C as 客户端
    participant G as 网关
    participant Q as 进程内队列
    participant L as 当前 Leader
    participant V as 验证节点
    participant R as 快照读取器
    C->>G: 签名 order
    G->>Q: 验签、授权、映射后逐项入队
    L->>Q: 按 view 拉取待处理命令
    L->>V: 提议区块及状态根
    V->>V: 重执行、验证状态根、共识提交
    V-->>Q: 从已提交状态读取回执
    Q-->>G: 返回执行结果及高度 h
    G->>R: 等待快照高度达到 h
    R-->>G: 已可查询
    G-->>C: 返回逐项 statuses
```

[队列](src/cluster/transport.rs) 在提案阶段保留命令，换届后新 Leader 可重新拉取。[验证节点](src/validators.rs) 构造提案时过滤父分支已有回执的命令，调用 `build_block_spot_v3` 执行撮合和结算。多个节点通知同一提交结果时，首次通知唤醒等待者。已提交的区块也可能包含业务拒单。

[回执映射器](src/api_server/exchange/receipt_mapper.rs) 对留在簿上的订单返回 `resting`。部分成交且继续挂单时另附 `totalSz`、`avgPx`。IOC 部分成交后撤销余量也会返回 `filled`，应以实际成交量判断是否全部成交。

### 撤单

```mermaid
sequenceDiagram
    participant C as 客户端
    participant G as 网关
    participant H as 队列与 HotStuff 集群
    participant R as 快照读取器
    C->>G: 新 nonce 签名 cancel 或 cancelByCloid
    G->>H: 按原 OID 或 Cloid 提交撤单命令
    H->>H: 校验目标订单，成功时撤余量并释放冻结
    H-->>G: 已提交撤单回执及高度 h
    G->>R: 等待快照高度达到 h
    R-->>G: 已可查询
    G-->>C: success 或逐项错误
    C->>G: orderStatus 查询原订单
    G-->>C: 成功撤单后为 canceled
```

## 5. 状态一致性

[CommittedStateReader](src/api_server/committed_state.rs) 约每 20 ms 读取四个 Store 的已提交高度、哈希及现货状态字节，从可读结果中选择最高且比上次更新的高度。释放读锁后才解码，状态字节未变时复用上次结果。创世快照没有高度，区别于高度 0 的首个提交块。

[交易执行器](src/api_server/exchange/executor.rs) 收到高度为 h 的回执后，还要等共享快照高度 **大于或等于 h** 才返回成功。因此成功后立即查询能读到该提交或更新的状态，无须等待全部副本同步到同一高度。两次查询之间仍可能有新提交。

### 行情订阅

```mermaid
sequenceDiagram
    participant C as 客户端
    participant W as WS V2
    participant F as HotStuffEventsSource
    participant P as Info 与已提交快照
    C->>W: subscribe l2Book @0
    W-->>C: subscriptionResponse
    W->>F: 请求首帧
    F->>P: 查询当前盘口
    P-->>F: 买卖档位
    F-->>W: 深度快照
    W-->>C: l2Book
    loop 每秒调度
        W->>F: 请求下一帧
        F->>P: 读取最新已提交盘口
        P-->>F: 买卖档位
        F-->>W: 深度快照
        W-->>C: l2Book
    end
```

推送与查询共享数据源，发送时间各自独立。两次调度之间的挂单和撤单可能只看到最终状态。网关对订单变化和用户成交按订阅去重，[公开成交](src/api_server/ws/event_source.rs) 按连接任务和订阅维护成交 ID 游标，无新增时返回空数组。断线后应重新订阅并查询订单和余额。

## 6. API 兼容性

| 入口 | 当前支持 |
|---|---|
| POST `/exchange`、`/exchange-v5` | `order`、`cancel`、`cancelByCloid`，每批 1 至 1000 项 |
| POST `/info`、`/info-v3` 行情 | `spotMeta`、`spotMetaAndAssetCtxs`、`allMids`、`l2Book`、`recentTrades`、`candleSnapshot`，`meta` 返回空 universe |
| 同上，订单与账户 | `openOrders`、`frontendOpenOrders`、`historicalOrders`、`orderStatus`、`userFills`、`userFillsByTime`、`spotClearinghouseState`、`userFees` |
| WS `/ws` | 上述交易和查询的 post 请求，以及 `allMids`、`l2Book`、`bbo`、`trades`、`candle`、`activeAssetCtx`、`openOrders`、`orderUpdates`、`userFills`、`userEvents`、`spotState` 订阅 |

仅支持 BTC/USDT（行情代码 `@0`，交易资产 ID `10000`），限价单可选 `Gtc`（持续挂单）、`Ioc`（立即成交并撤余量）、`Alo`（只挂单）。使用 `grouping="na"`、`reduceOnly=false`，省略 builder。不支持触发单、组合单、永续、杠杆或多账户交易。

`spotState` 需传 `isPortfolioMargin=false`。不支持深度分组或按时间合并成交。行情时间采用验证节点逻辑时间，不能直接当作现实日期使用。更多字段限制见 [API_SERVER.md](API_SERVER.md)。

## 7. 快速启动

以下命令均从仓库根目录执行。准备好项目 Rust 工具链、Cargo、curl 和 Python 3。终端 A 启动网关并保持运行。

```bash
export VELDRA_GATEWAY_ADDR=127.0.0.1:39006
export VELDRA_NETWORK=testnet
export VELDRA_ACCOUNTS=0x7e5f4552091a69125d5dfcb7b8c2659029395bdf
cargo run -p hotstuff_demo_v3 --bin hotstuff_gateway_v3
```

以上均为默认值。`VELDRA_ACCOUNTS` 只接受一个 20 字节地址。默认地址对应公开测试私钥整数 1，初始余额为 10 BTC 和 100000 USDT。**只在本机使用，切勿存入真实资产或暴露到公网。** 更换地址需同步更换签名者，下面的客户端使用默认账户。

终端 B 查询市场和盘口。新集群的 `levels` 两侧均为空。没有双边报价时 `allMids` 回退到最近成交价，两者均缺失时返回空对象。

```bash
curl -sS http://127.0.0.1:39006/info -H 'Content-Type: application/json' -d '{"type":"spotMeta"}'
curl -sS http://127.0.0.1:39006/info -H 'Content-Type: application/json' -d '{"type":"l2Book","coin":"@0"}'
```

## 8. SDK 接入

### Python 下单、订阅和撤单

在终端 B 创建虚拟环境。以下为本地验证使用的版本。

```bash
python3 -m venv /tmp/veldra-dex-venv
source /tmp/veldra-dex-venv/bin/activate
python -m pip install hyperliquid-python-sdk==0.24.0 websocket-client==1.9.2
```

先在刚启动的网关运行[完整集成测试](src/api_server/tests/sdk.py)。它通过 HTTP 挂单，通过 WS 查询和撤单，检查未授权签名、跨协议重放、订单更新、深度和余额恢复。末行应为 `SDK / HTTP / WS passed`。

```bash
python lib/veldra_dex/hotstuff_demo_v3/src/api_server/tests/sdk.py
```

下面的独立示例在挂单后订阅盘口首帧，再通过 SDK 按 OID 撤单。默认只有一个 buyer，结算拒绝自成交，因此示例验证挂单和撤单。成交分支由 Rust 测试引入额外 maker 验证。

```bash
python - <<'PY'
import json, time, websocket
from contextlib import closing
from eth_account import Account
from hyperliquid.exchange import Exchange
from hyperliquid.info import Info
from hyperliquid.utils.types import Cloid

url = "http://127.0.0.1:39006"
wallet = Account.from_key((1).to_bytes(32, "big"))
user = wallet.address.lower()
ex = Exchange(wallet, url, timeout=20)
info = Info(url, skip_ws=True, timeout=20)
cloid = Cloid.from_int(time.time_ns())
print("cloid", cloid)
reply = ex.order("BTC/USDT", True, 1, 100, {"limit": {"tif": "Gtc"}}, cloid=cloid)
print(reply)
oid = reply["response"]["data"]["statuses"][0]["resting"]["oid"]
try:
    print(info.query_order_by_oid(user, oid)["order"]["status"])
    with closing(websocket.create_connection("ws://127.0.0.1:39006/ws", timeout=10)) as ws:
        ws.send(json.dumps({"method": "subscribe", "subscription": {"type": "l2Book", "coin": "@0"}}))
        while True:
            frame = json.loads(ws.recv())
            if frame["channel"] == "error":
                raise RuntimeError(frame)
            if frame["channel"] == "l2Book":
                print(frame["data"]["levels"])
                break
finally:
    print(ex.cancel("BTC/USDT", oid))
print(info.query_order_by_cloid(user, cloid)["order"]["status"])
PY
```

应依次看到 `resting`、`open`、价格为 100 的买档、撤单 `success` 和 `canceled`。

### Veldra Rust SDK

```bash
cargo run -p hotstuff_demo_v3 --bin gateway_client -- buy 100 1
```

[可运行的 Rust 示例](src/bin/gateway_client.rs) 用 `SharedNonce` 生成 nonce 和对应 Cloid，构造 `AssetId(10000)` 的 Gtc 限价单，通过 `ExchangeClient::execute` 签名提交。取出回执 OID 后，用 `InfoClient::query` 发送 `InfoRequest::OrderStatus`。在空簿上预期输出 `status=open`。该客户端保留挂单，再次运行完整集成测试前请重启演示网关。

## 9. 异常处理

先检查顶层 `status`。即使 HTTP 请求成功且顶层为 `ok`，也要逐项检查 `response.data.statuses`。

| 现象 | 客户端处理 |
|---|---|
| `Duplicate or stale nonce` 或 `Invalid nonce` | 检查跨协议重复、时钟和窗口。授权通过后 nonce 已记录，后续失败也可能消耗 nonce。先核对原订单。 |
| `Consensus busy` | 并发槽位已满，此次请求尚未进入 nonce 校验。降低并发并退避。 |
| `Commit timeout, outcome unknown` 或连接中断 | 网关最多等待 15 秒，包含等待快照可见的时间。已入队命令仍可能提交。按原 Cloid 或 OID 反复查询，暂时查不到也不能判定失败。避免换 nonce 盲目重发。 |
| 批量部分成功 | 返回项与输入下标对应，各项独立提交。保留成功项，只对确认失败且已修正的项发新请求。 |
| `Committed state unavailable` | 暂停交易并检查读取线程及节点日志。同一高度出现不同哈希或状态会停止发布。解码失败则跳过本轮，快照可能滞后。恢复后先核对未决订单。 |

## 10. 部署与演进

当前一个进程内运行四个等权验证节点，使用临时密钥、`StubNetwork` 和彼此独立的内存 Store。停止进程会丢失订单、余额变更和 nonce 记录。四个节点共享进程故障风险，不能验证跨主机容灾。

跨机共识通信、持久化恢复、独立网关和查询服务属于后续规划。当前拓扑和目标架构见 [DEX_DEPLOYMENT.md](DEX_DEPLOYMENT.md)。修改后端后可从仓库根目录运行以下测试，再用第 8 节脚本验证客户端行为。

```bash
cargo test -p hotstuff_demo_v3
```
