# HotStuff Demo v3

部署架构、交易生命周期、多机目标设计和故障边界见[DEX 部署架构文档](DEX_DEPLOYMENT.md)。

在工作区根目录打开两个终端。

## 终端一启动服务端

```sh
cargo run -p hotstuff_demo_v3
```

服务端创建四个等权验证节点和进程内 StubNetwork，监听 `127.0.0.1:39005`。
看到启动提示后即可提交请求。服务端不会自动下单，按 Ctrl+C 停止。

## 终端二运行客户端

```sh
cargo run -p hotstuff_demo_v3 --bin client
```

客户端通过 `POST /commands` 下单，收到成功提交回执后按同一 Cloid 撤单。
每条回执打印为一行 JSON。客户端退出后服务端继续运行，可以重复执行上述命令。
每次运行随机生成一个 64 位订单 ID，并据此生成 Cloid 和两个不同的请求 ID。
示例命令见 `src/lib.rs` 中的 `examples`。

## 提交语义

- HTTP 200 表示区块已提交。`result.Place` 或 `result.Cancel` 下的 `Ok` 保留完整变更，`Err` 保留结构化错误。业务拒单为 `Place.Ok.Rejected`。
- 回执含交易对手订单和余额，仅供本地 Demo 使用。请重启内存集群，旧版回执不兼容。
- 空白请求 ID 返回 400，进程内重复 ID 返回 409。
- 等待 15 秒后返回 504。命令仍在队列中，可能稍后执行。用新 ID 重试可能重复交易。

API 只依赖 CommandTransport。集群按 view 将队列开放给当前 Leader。
验证节点根据父分支的回执过滤已执行命令，分叉切换后可重新打包。
只有提交事件能从已提交状态读取回执并唤醒 HTTP 请求。

演示将请求 ID 和账本保存在内存中，进程退出后清空。同步存储与共识回调
在 Tokio 异步任务之外运行，HTTP 等待使用异步锁和 oneshot 通道。

## 运行测试

```sh
cargo test --locked -p hotstuff_demo_v3
```
