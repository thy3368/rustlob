# 本地协议兼容性矩阵

## V2 独立证据（2026-12-21）

- 公开行情样例覆盖 Info 的 allMids、meta、metaAndAssetCtxs、spotMeta、l2Book、recentTrades，以及 WS 的 allMids、trades、bbo、l2Book 和 l2Book 订阅、退订确认。已对齐 recentTrades 的 users、spotMeta 的 deployerTradingFeeShare 以及确认帧中的 nSigFigs、mantissa、fast 默认值。
- 文档样例核对 order 的 resting、filled、error 和 cancel 的 success。5 组嵌套动作的 21 个已建模变体均验证本地受理，未确认真实部署或验证者业务执行。
- openOrders、frontendOpenOrders、approvedBuilders、extraAgents、delegations 同时覆盖本地空集合和有数据的响应。
- 仅本地空集合且有非空参照的 6 项为 perpsAtOpenInterestCap、outcomeTemplates（公开服务），userTwapSliceFills、userVaultEquities、delegatorHistory、delegatorRewards（文档）。userFunding、userTwapSliceFillsByTime、twapHistory、validatorStats 无独立非空参照。官方对仅含 type 的 validatorStats 请求返回 422，本地为 200 空数组，列为已知差异。

## 强类型协议状态

Exchange V5 的 HTTP Request Envelope、Signature、49 个顶层 Action、已建模嵌套命令及主要响应状态已提供 Serde 类型。验签按类型化动作分类，并从原始有序 JSON 读取签名数据，以保持 MessagePack 与 Action Hash 的输入顺序和字符串数值精度。Gateway 的 ExchangeExecutor 与离线模拟器使用强类型命令和结果。HotStuff 执行器使用强类型命令，但仅执行 order、cancel 和 cancelByCloid。部署、验证者子操作及所有可选字段仍需用固定 SDK 的全量变体样例核对，不能据顶层 Action 覆盖宣称所有子变体均已验证。离线账户投影和 ledger 仍以 JSON 值存储。

2026-12-19 核对 [官方 API](https://hyperliquid.gitbook.io/hyperliquid-docs/for-developers/api) 与 [Python SDK 0.24.0](https://github.com/hyperliquid-dex/hyperliquid-python-sdk/tree/2fdb18f9517675ea03695a0962bd19eece9c83f0)。官方页面不带独立版本号，以下标识为本次读取的 Markdown 内容 SHA-256。

- [exchange-endpoint](https://hyperliquid.gitbook.io/hyperliquid-docs/for-developers/api/exchange-endpoint) `812ecf7e87ec0470428faa824ab74581907e228c317ff5beb6ef96177ab773ed`
- [info-endpoint](https://hyperliquid.gitbook.io/hyperliquid-docs/for-developers/api/info-endpoint) `eb109e17003dd00c36cbdfd3afe58cdc649224b450180f331a9a07ea6f412b10`
- [info-endpoint/perpetuals](https://hyperliquid.gitbook.io/hyperliquid-docs/for-developers/api/info-endpoint/perpetuals) `7005067fade13f2b1b1d2a3364ccae6e32c1edf46565f652b2bc3afd915ac1a7`
- [info-endpoint/spot](https://hyperliquid.gitbook.io/hyperliquid-docs/for-developers/api/info-endpoint/spot) `21c91d3e4663c14824da07057f2d8e48a3b93721147caa881787d91acace974f`
- [websocket/subscriptions](https://hyperliquid.gitbook.io/hyperliquid-docs/for-developers/api/websocket/subscriptions) `c4cea7564200d73225dca03aca50bca203fab23a44aeced559614631b2b500fa`
- [websocket/post-requests](https://hyperliquid.gitbook.io/hyperliquid-docs/for-developers/api/websocket/post-requests) `e6c053889fa947b54e5679c055e09ee8acca668b6520593f83c34779d1a37420`
- [rate-limits-and-user-limits](https://hyperliquid.gitbook.io/hyperliquid-docs/for-developers/api/rate-limits-and-user-limits) `e137322c6855545159bb8a6d6fe87ba9baa540f64ea43f48ff990d1d37618f34`

## Exchange

`tests/exchange_compatibility.rs` 检查六条 SDK 签名向量，覆盖两个网络、vault、过期时间、MessagePack、Action Hash、EIP-712 和恢复地址。USD 转账仅核对用户签名摘要与地址。固定向量由 `tests/sdk_compatibility/vectors.py` 生成。下表的 check、actions 和 ws_suite 对应 `tests/sdk_compatibility/blackbox.py` 中的函数。成功受理表示验证签名与基础字段后返回模拟结果，未实现业务状态变化。

|动作|本地行为|证据|
|---|---|---|
|order|挂单、成交、替换或取消|check、ws_suite、Rust 批量测试|
|batchModify|挂单、成交、替换或取消|check、ws_suite、Rust 批量测试|
|cancel|挂单、成交、替换或取消|check、ws_suite、Rust 批量测试|
|modify|替换、按编号取消、到期访问时取消|actions|
|cancelByCloid|替换、按编号取消、到期访问时取消|actions|
|scheduleCancel|替换、按编号取消、到期访问时取消|actions|
|twapOrder|建立或取消记录，不自动执行策略|actions|
|twapCancel|建立或取消记录，不自动执行策略|actions|
|trailingStop|建立或取消记录，不自动执行策略|actions|
|updateLeverage|写入 activeAssetData|check|
|usdSend|记录模拟账本|check|
|sendAsset|记录模拟账本，不转移余额|actions|
|agentSendAsset|记录模拟账本，不转移余额|actions|
|spotSend|记录模拟账本，不转移余额|actions|
|withdraw3|记录模拟账本，不转移余额|actions|
|usdClassTransfer|记录模拟账本，不转移余额|actions|
|noop|签名与 nonce 校验|check、actions|
|approveAgent|保存本地授权、子账户或额度|actions|
|approveBuilderFee|保存本地授权、子账户或额度|actions|
|createSubAccount|保存本地授权、子账户或额度|actions|
|reserveRequestWeight|保存本地授权、子账户或额度|actions|
|userDexAbstraction|保存抽象模式|actions|
|agentEnableDexAbstraction|保存抽象模式|actions|
|userSetAbstraction|保存抽象模式|actions|
|agentSetAbstraction|保存抽象模式|actions|
|convertToMultiSigUser|多签阈值、地址和重复签名检查|actions 覆盖 L1 和 USD 转账内层|
|multiSig|多签阈值、地址和重复签名检查|actions 覆盖 L1 和 USD 转账内层|
|cDeposit|质押余额，签名字段按文档推定|actions 自定义 typed data|
|cWithdraw|质押余额，签名字段按文档推定|actions 自定义 typed data|
|tokenDelegate|委托和质押余额|actions|
|cDeposit2|委托和质押余额|actions|
|updateIsolatedMargin|成功受理|actions|
|topUpIsolatedOnlyMargin|成功受理|actions|
|subAccountTransfer|成功受理|actions|
|subAccountSpotTransfer|成功受理|actions|
|vaultTransfer|成功受理|actions|
|hip3LiquidatorTransfer|成功受理|actions|
|setReferrer|成功受理|actions|
|evmUserModify|成功受理|actions|
|claimRewards|成功受理|actions|
|validatorL1Stream|成功受理|actions|
|authorizeAqav2Role|成功受理|actions|
|gossipPriorityBid|成功受理|actions|
|spotDeploy|模拟受理|actions 10 个已建模变体|
|perpDeploy|模拟受理|actions 2 个已建模变体|
|CSignerAction|模拟受理|actions 2 个已建模变体|
|CValidatorAction|模拟受理|actions 3 个已建模变体|
|userOutcome|成功受理|actions 四种变体|
|sendToEvmWithData|签名字段推定，账本模拟|actions 自定义 typed data，未获官方向量|

## Info

每行均有 `fixtures/info/queries.json` 请求、Rust 的 query_catalog 校验，以及 ws_suite 中的 SDK HTTP 与 WebSocket Post 对比。这里比较同一离线后端的两种传输结果。尚未与官方在线服务对每个字段、错误和边界做差分。

|查询|本地行为|
|---|---|
|allMids|按离线市场构造|
|meta|按离线市场构造|
|metaAndAssetCtxs|按离线市场构造|
|spotMeta|按离线市场构造|
|spotMetaAndAssetCtxs|按离线市场构造|
|perpDexs|按离线市场构造|
|allPerpMetas|按离线市场构造|
|perpCategories|合成快照，部分字段使用默认值|
|perpConciseAnnotations|合成快照，部分字段使用默认值|
|perpDeployAuctionStatus|合成快照，部分字段使用默认值|
|perpsAtOpenInterestCap|无样本，空数组或 null|
|predictedFundings|合成快照，部分字段使用默认值|
|allBorrowLendReserveStates|合成快照，部分字段使用默认值|
|spotPairDeployAuctionStatus|合成快照，部分字段使用默认值|
|outcomeMeta|合成快照，部分字段使用默认值|
|outcomeTemplates|无样本，空数组或 null|
|exchangeStatus|合成快照，部分字段使用默认值|
|validatorStats|无样本，空数组或 null|
|l2Book|精度或时间范围，另见 aggregation_time_and_dex 和 interval_boundaries|
|perpAnnotation|按离线市场构造|
|recentTrades|按离线市场构造|
|openOrders|读取本地账户状态|
|frontendOpenOrders|读取本地账户状态|
|userFills|读取本地账户状态|
|userRateLimit|读取本地账户状态|
|historicalOrders|读取本地账户状态|
|userTwapSliceFills|无样本，空数组或 null|
|twapHistory|无样本，空数组或 null|
|subAccounts|读取本地账户状态|
|userVaultEquities|无样本，空数组或 null|
|userRole|读取本地账户状态|
|portfolio|合成快照，部分字段使用默认值|
|referral|合成快照，部分字段使用默认值|
|userFees|合成快照，部分字段使用默认值|
|delegations|读取本地账户状态|
|delegatorSummary|读取本地账户状态|
|delegatorHistory|无样本，空数组或 null|
|delegatorRewards|无样本，空数组或 null|
|userDexAbstraction|读取本地账户状态|
|userAbstraction|读取本地账户状态|
|borrowLendUserState|合成快照，部分字段使用默认值|
|approvedBuilders|读取本地账户状态|
|clearinghouseState|合成快照，部分字段使用默认值|
|spotClearinghouseState|合成快照，部分字段使用默认值|
|spotDeployState|合成快照，部分字段使用默认值|
|extraAgents|读取本地账户状态|
|userToMultiSigSigners|读取本地账户状态|
|userFunding|无样本，空数组或 null|
|userNonFundingLedgerUpdates|读取本地账户状态|
|userFillsByTime|读取本地账户状态|
|userTwapSliceFillsByTime|无样本，空数组或 null|
|fundingHistory|按离线市场构造|
|orderStatus|读取本地账户状态|
|maxBuilderFee|读取本地账户状态|
|activeAssetData|读取本地账户状态|
|perpDexLimits|合成快照，部分字段使用默认值|
|perpDexStatus|合成快照，部分字段使用默认值|
|vaultDetails|无样本，空数组或 null|
|candleSnapshot|精度或时间范围，另见 aggregation_time_and_dex 和 interval_boundaries|
|tokenDetails|按离线市场构造|
|borrowLendReserveState|合成快照，部分字段使用默认值|
|settledOutcome|无样本，空数组或 null|
|outcomeDeployerLimits|合成快照，部分字段使用默认值|

## WebSocket

`fixtures/ws/subscriptions.json` 每项均在 subscription_replay 读取两帧，并由 ws_suite 在真实连接订阅、收取首帧和退订。另测官方 SDK l2Book 订阅、更新和退订、控制帧 Ping/Pong、应用 ping、无效订阅、重复订阅、Post ID、HTTP 与 WS 共用 nonce 和两套启动器挂载。压缩流通过 Python 的 Base64 和 zlib 原始 DEFLATE 独立解码。

|订阅|本地行为|
|---|---|
|notification|快照或周期性模拟事件|
|webData2|SDK 旧版，字段子集|
|webData3|快照或周期性模拟事件|
|orderUpdates|快照和记录差分|
|userEvents|快照和记录差分|
|userFills|快照和记录差分|
|userFundings|空事件集|
|userNonFundingLedgerUpdates|快照和记录差分|
|userTwapSliceFills|空事件集|
|userTwapHistory|空事件集|
|allDexsClearinghouseState|快照或周期性模拟事件|
|twapStates|快照或周期性模拟事件|
|clearinghouseState|快照或周期性模拟事件|
|openOrders|快照或周期性模拟事件|
|spotState|快照或周期性模拟事件|
|candle|快照或周期性模拟事件|
|l2Book|快照或周期性模拟事件|
|trades|快照或周期性模拟事件|
|activeAssetCtx|快照或周期性模拟事件|
|bbo|快照或周期性模拟事件|
|activeAssetData|快照或周期性模拟事件|
|l2|首帧 s，依次交替 c 与 u，模拟最优档数量变化|
|allMids|快照或周期性模拟事件|
|fastAssetCtxs|压缩上下文，全量重复推送|
|pac|压缩上下文，全量重复推送|
|sac|压缩上下文，全量重复推送|
|allDexsAssetCtxs|快照或周期性模拟事件|
|outcomeMetaUpdates|空事件集|

## 已知差异和适用范围

- 仅支持 README 中的市场。未接入真实账户、余额、仓位、风险、拍卖与链上执行。按单一买卖价模拟成交。每单至多一笔成交，aggregateByTime 没有多笔合并场景。订单与历史存储随进程增长。
- Candle 最多 5000 根，按固定时间步长采样，1M 视为 30 天。资金费率最多 500 条。成交查询检查最近 10000 条并限制为 2000 条。边界、排序、舍入、DEX 别名和部分可选字段尚未实网核实。
- 仅允许已创建的子账户作为 vaultAddress。开放账户模式下任意恢复地址均可使用独立账户。多签内层其他用户签名、部分代理权限、签名链、各类错误原文和状态码未完全对齐。
- 每 IP 固定一分钟窗口，最多 10 条连接、30 次新建、1000 个订阅、10 个用户、2000 条入站消息。逐连接串行 Post。队列上限 128，慢客户端断开，闲置 60 秒关闭。未做完整限流、控制帧、断线和慢消费者压力验证。未模拟 REST 权重与全网拥塞。
- 性能检查是本地 SDK 顺序执行 100 次 allMids 的耗时，受编译负载影响。未做发布级延迟基准或完整变异覆盖。
