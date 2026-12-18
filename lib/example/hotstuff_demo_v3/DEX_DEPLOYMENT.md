# HotStuff Demo V3 的 DEX 部署架构

本文记录当前可运行的本机 Demo，以及未来多机部署的目标设计。目标设计中的跨机网络、持久化、网关和查询服务尚未实现，图示只供规划使用。

## 当前单机部署

下面的四个 Validator、API 和共识网络均在一个服务端进程中运行。每个 Validator 有自己独立的内存 Store。

~~~mermaid
flowchart TB
    Client[DEX Client]
    subgraph Server[单机服务端进程]
        API[Axum API Server]
        Queue[InProcessLeaderTransport]
        Network[StubNetwork]
        subgraph Cluster[HotStuff Cluster]
            V0[Validator 0]
            V1[Validator 1]
            V2[Validator 2]
            V3[Validator 3]
        end
        V0 --- S0[(Store 0)]
        V1 --- S1[(Store 1)]
        V2 --- S2[(Store 2)]
        V3 --- S3[(Store 3)]
        API --> Queue
        Queue -->|当前 Leader 拉取| Cluster
        Cluster <--> Network
        Cluster -->|Committed Receipt| Queue
    end
    Client <-->|HTTP 39005| API
~~~

| 组件 | 当前实现 |
|---|---|
| API Server | Axum，绑定 127.0.0.1:39005 |
| 命令路由 | InProcessLeaderTransport，进程内内存队列和回执等待通道 |
| 共识节点 | 4 个各持一票的 Validator，进程启动时生成临时 Ed25519 密钥 |
| 共识网络 | StubNetwork，进程内同步消息通道 |
| 撮合执行 | 每个节点验证提案时独立调用 build_block_spot_v3 执行撮合和结算 |
| 账本存储 | 每个节点独立的内存 Store，无磁盘持久化 |
| Chain ID | 7 |
| 最大 View 时间 | 配置为 1500 ms |
| HTTP 提交等待 | 15 秒，超时返回 504 |

客户端将下单与撤单以 JSON 发送至 POST /commands。HTTP 200 表示请求对应的区块已提交。result.Place 或 result.Cancel 中的 Ok 保留执行变更，Err 保留结构化业务或执行错误。业务拒单仍是已提交结果，例如 Place.Ok.Rejected。

## 交易执行链路

~~~mermaid
sequenceDiagram
    participant C as DEX Client
    participant A as Axum API
    participant Q as InProcessLeaderTransport
    participant L as 当前 Leader
    participant H as HotStuff Validators
    participant S as 各节点 Store
    C->>A: POST /commands 下单或撤单
    A->>Q: 校验 request_id 并入队
    Q-->>A: 等待提交回执
    L->>Q: 按当前 view 提取待处理命令
    Q-->>L: 返回尚无父分支回执的命令
    L->>H: 提议区块
    H->>H: 各节点独立撮合、结算并验证状态根
    H->>S: 共识提交区块与状态更新
    S-->>H: 提交事件
    H->>Q: 读取已提交状态中的回执并通知
    Q-->>A: 返回对应 request_id 的回执
    A-->>C: HTTP 200 与 CommittedReceipt
~~~

request_id 不能为空白，空白值返回 HTTP 400。进程内已经使用过的 ID 返回 HTTP 409，ID 在首次入队时保留，即使命令还未提交。提交事件会从该节点的已提交状态按请求 ID 读取回执；多个节点通知同一回执时，只有第一个通知唤醒等待者。

命令在提案时不会出队。Transport 跟踪当前 view，只允许该 view 对应的 Leader 拉取命令。切换 view 后，新 Leader 可以再次读取队列。构造提案时，会过滤父分支已有回执的命令，因此未提交命令可随新 Leader 重新打包；某请求在先前分叉上曾有回执，但该分叉回滚后，也可在新分支重新执行。已提交回执通过区块提交事件从已提交状态读取，再完成队列移除和 HTTP 唤醒。

HTTP 等待超过 15 秒返回 504，但取消等待不会撤销已入队命令。命令仍可能提交，新请求 ID 重试可能导致重复交易。重复使用原 ID 会被拒绝，因此客户端应保留原请求 ID，并在超时后避免盲目使用新 ID 重试。

## 多机目标架构

以下图示描述后续目标，不代表已有可运行的多机部署方式。

~~~mermaid
flowchart TB
    Client[DEX Client]
    Internet((公网))
    subgraph Edge[公网接入区]
        LB[Load Balancer]
        GW[API Gateway
认证与限流]
        ReadAPI[Read API]
    end
    subgraph Private[私有服务网络]
        CT[CommandTransport
Leader 路由与回执关联]
        IDX[Indexer]
        subgraph Validators[共识执行与存储层]
            subgraph Host0[Validator 主机 0]
                V0[Validator 0
DEX Executor]
                D0[(持久化 Store 0)]
                V0 --> D0
            end
            subgraph Host1[Validator 主机 1]
                V1[Validator 1
DEX Executor]
                D1[(持久化 Store 1)]
                V1 --> D1
            end
            subgraph Host2[Validator 主机 2]
                V2[Validator 2
DEX Executor]
                D2[(持久化 Store 2)]
                V2 --> D2
            end
            subgraph Host3[Validator 主机 3]
                V3[Validator 3
DEX Executor]
                D3[(持久化 Store 3)]
                V3 --> D3
            end
        end
        V0 <-->|内部共识网络| V1
        V1 <-->|内部共识网络| V2
        V2 <-->|内部共识网络| V3
        V3 <-->|内部共识网络| V0
        V0 --> IDX
        V1 --> IDX
        V2 --> IDX
        V3 --> IDX
    end
    Client <-->|HTTPS| Internet
    Internet --> LB --> GW --> CT
    CT --> Validators
    IDX --> ReadAPI
    ReadAPI --> GW
~~~

| 部署层 | 组件 | 职责 |
|---|---|---|
| 接入层 | Load Balancer、API Gateway | 公网 TLS 接入、认证、限流，并将读请求交给 Read API |
| 命令层 | CommandTransport | 请求转发、Leader 路由、请求与提交回执关联 |
| 共识层 | 4 台独立 Validator 主机 | 跨主机 HotStuff 共识、区块同步和提交 |
| 执行层 | 每台主机内的 DEX Executor | 对区块命令执行确定性撮合、余额更新与状态根计算 |
| 存储层 | 每台主机的独立持久化存储 | 持久保存区块、账本、回执及重启恢复所需状态 |
| 查询层 | Indexer、Read API | 从已提交区块构建索引，查询交易、订单及行情 |

公网入口只开放负载均衡和 API Gateway。Validator 之间的共识和区块同步流量走受控的内部网络，节点端口不暴露公网。命令转发访问 Validator 的内部入口应采用相互认证和最小权限控制。节点签名密钥应由独立密钥管理设施保护，按节点身份配置并支持轮换。固定身份、共识网络、创世配置和密钥管理流程均需先设计和实现。

故障应按边界隔离。API 或 Gateway 故障影响接入，Indexer 或 Read API 故障影响查询，单 Validator 故障由共识节点容错处理。四个等权验证节点的总权重为 4，共识证书门槛为至少 3 票。按 HotStuff 的四节点、三分之二以上投票门槛，在同步性假设成立且网络最终恢复到协议可推进状态等前提下，系统可容忍至多一个拜占庭节点。发生网络分区时，只有能取得足够有效票数的一侧可提交区块，失去法定票数的一侧停止推进。此容错结论不覆盖共享宿主机、电源或网络造成的相关故障，也不保证分区期间两侧都可用。

## 从单机演进到多机

| 顺序 | 当前组件或能力 | 改造内容 |
|---|---|---|
| 1 | cluster::start 每次随机生成四个身份，统一在进程内初始化创世状态 | 提供独立 Validator 启动入口、固定且持久的节点身份，并部署完全一致的创世配置 |
| 2 | StubNetwork 在进程内通过消息通道传递消息 | 实现具认证、超时、重连和区块同步能力的跨主机 HotStuff 网络 |
| 3 | 每个 Validator 使用内存 Store | 接入事务性持久化存储，设计崩溃恢复、状态校验和备份恢复流程 |
| 4 | InProcessLeaderTransport 只支持同进程入队与回执等待 | 建设跨节点命令传输、Leader 路由、请求幂等和持久化回执关联 |
| 5 | 仅有提交 HTTP 接口，无独立索引、认证和监控 | 建设 Indexer 与 Read API，再补访问控制、审计、告警和运行监控 |

直接运行四份当前服务会创建四个独立集群。各进程会生成不同的临时密钥、各自构造四个本地 Validator，并使用进程内 StubNetwork，彼此无法组成同一个跨机共识集群。

## 启动、交易验证与测试

在仓库根目录的一个终端启动服务端：

~~~sh
cargo run -p hotstuff_demo_v3
~~~

看到服务已启动提示后，在另一个终端运行客户端：

~~~sh
cargo run -p hotstuff_demo_v3 --bin client
~~~

客户端创建一个随机订单 ID 和对应 Cloid，先提交下单，再以同一 Cloid 提交撤单。每条成功 HTTP 响应会打印一行 JSON 回执。检查两条回执的 request_id 是否分别对应 place-<订单ID> 和 cancel-<订单ID>，以及 height 和 result 字段。成功下单应有 Place.Ok，其后撤单应有 Cancel.Ok。业务拒单或撤单失败时，HTTP 仍表示区块已提交，需进一步检查结构化的 Err 字段。

运行 Demo 测试：

~~~sh
cargo test --locked -p hotstuff_demo_v3
~~~

测试覆盖 HTTP 等待提交、并发请求回执关联、相同请求 ID 拒绝、空白 ID 拒绝、超时后命令仍保留、Leader 切换后队列保留，以及撮合和回执与直接执行结果一致。

## 故障边界与安全限制

| 场景 | 当前 Demo 行为或限制 |
|---|---|
| Leader 切换 | 提案不会移除排队命令，新 Leader 可按新 view 再次检查并打包；演示测试覆盖队列保留 |
| HTTP 超时 | 15 秒后返回 504。接收等待结束，命令仍在进程内队列，稍后仍可能执行 |
| 重复请求 ID | 进程运行期间 ID 首次入队后即保留，再次使用返回 409，即使前次还在等待 |
| 服务端退出 | 进程内队列、临时密钥和各节点内存账本全部丢失，不能从重启中恢复 |
| 多机节点宕机 | 目标系统需验证剩余节点可形成法定人数，并在恢复后同步区块；当前 Demo 不支持多机 |
| 多机网络分区 | 目标系统中缺少足够投票的分区应停止提交，网络恢复后依靠区块同步追赶；当前 Demo 无跨机网络 |
| 多机节点恢复 | 目标系统需以固定身份重启并从可信持久化状态或区块同步恢复；当前 Demo 的临时身份和内存状态无法支持此流程 |

Demo 在启动时随机生成节点密钥，没有生产级持久密钥管理。账本和请求去重状态都在内存中，单个服务端进程退出会使整套演示集群停止并丢失状态。回执包含订单变更、交易对手和余额等敏感业务信息，只适合本机演示；生产 API 应实施授权、字段最小化、传输加密及访问审计。当前 API 绑定回环地址，HTTP 提交服务与四个 Validator 同处一个进程，单进程故障会同时影响接入和整组共识节点。
