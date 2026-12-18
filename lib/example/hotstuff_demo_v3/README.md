# HotStuff Demo v3

在工作区根目录运行演示或测试。

```sh
cargo run --locked -p hotstuff_demo_v3
cargo test --locked -p hotstuff_demo_v3
```

启动时创建四个等权验证节点和进程内 StubNetwork，在本机随机端口提供
`POST /commands`。内置客户端等待下单提交后再撤单，打印两条回执后退出。
请求结构和示例见 `client::examples`。

- HTTP 200 表示区块已提交。检查 `applied` 和 `error` 判断业务结果。
- 空白请求 ID 返回 400，进程内重复 ID 返回 409。
- 等待 15 秒后返回 504。命令仍在队列中，可能稍后执行。用新 ID 重试可能重复交易。

API 只依赖 CommandTransport。集群按 view 将队列开放给当前 Leader。
验证节点根据父分支的回执过滤已执行命令，分叉切换后可重新打包。
只有提交事件能从已提交状态读取回执并唤醒 HTTP 请求。

演示将请求 ID 和账本保存在内存中，进程退出后清空。同步存储与共识回调
在 Tokio 异步任务之外运行，HTTP 等待使用异步锁和 oneshot 通道。
