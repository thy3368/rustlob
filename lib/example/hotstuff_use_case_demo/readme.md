# 流程

- 启动 http server; 和 node
- 用curl 发命令
- client 调用 http server(/Users/hongyaotang/src/rustlob/lib/example/veldra_inbound_adapter/src/bootstrap/Internet/exchange_v2) 调用




- 验证器：出包 验证包等等
- 集群：配置验证器间怎么通信，启动验证器（支持stud和
- api 服务：接受客户端命令，转给发集群leader，出包后将cmd对应的结果返回给client
- 客户端：连接api服务提交下单等cmd,出包后返回结果