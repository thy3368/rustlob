# V3 历史基准

当前接口和测试命令见 [V4 迁移记录](USE_CASE_V4_MIGRATION.md)。以下为迁移前的测量记录。

## FSM V4 与 Block Arena

10 个实体均通过静态分发实现 `FsmKernelV4`。业务入口只推导一次，成功时返回新实体与独立的 V7 事件。

```rust
use common_entity::fsm_v4::FsmV4;
let (after, event) = before.transition(command, arena)?;
let changed = UpdatedEntityEvents::new(after, [event]);
```

`UpdatedEntityEvents::empty` 只初始化状态和定长 ArrayVec。连续迁移使用 `transition_from(arena, &before, command)`，容量不足在执行前返回 BufferExhausted。失败保留已提交事件。单独冻结的 `FreezeSpotOrderV2AfterChanges.event` 初始化为 None，成功时为 Some。

```rust
let mut arena = Bump::with_capacity(block_capacity);
for commands in blocks {
    {
        let execution = build_block_spot_v3(&arena, commands, &mut state)?;
        persist(&execution)?;
    }
    arena.reset();
}
```

每块按所有命令、失败尝试、创建事件、临时集合及对齐开销预留空间。每次 FSM 迁移预留 FIELD_COUNT 项元数据和两列 u64 值，另加下表的载荷。V7 的 128 位数使用载荷区，每个非空旧值或新值占 16 字节。其他内联数值无需载荷。不可变字段不参与预算。

| 实体 | 载荷上限 B | 计算依据 |
|---|---:|---|
| BalanceV2 | 64 | 可用、冻结各两值 |
| SpotAccount | 84 | 新旧操作人各 42 字节 |
| BalanceLedgerV3 | 64 | 四个余额从空值写入 |
| SpotOrderV7 | 192 | 改单最多五对金额或数量，加新旧 Cloid |
| SpotTradeV3 | 0 | 仅状态与版本时间 |
| PerpOrderV3 | 96 | 价格与两项数量 |
| PerpTradeV3 | 128 | 两方的起始仓位和盈亏 |
| PerpPositionV3 | 192 | 数量、均价、盈亏、费用、两项资金费 |
| PositionV4 | 128 | 数量、均价、两项资金费 |
| UserFunding | 0 | 结算不改金额和参与方 |

## 2026-12-17 Release 对比

```sh
cargo test --release -p use_case_executor --test v4_perf -- --ignored --nocapture
```

每场景预热 500 次，计时 10,000 次，窗口内不重置 Arena 并检查未扩容。单实体使用 64 MiB，其他场景使用 256 MiB。首次含输出初始化与析构，稳态复用容器。Executor 克隆内存快照，sink 用 black_box 消费结果。Block 执行两笔限价挂单，含初态克隆、回放和候选状态提交，不含持久化。

延迟单位 ns。Arena 净消耗为每次平均字节，峰值为 V4 每次调用在结果仍存活时观测到的最大增量。堆列为每次平均次数/字节，重分配只计新增字节。原有场景的堆计数和字节前后相同。箭头表示迁移前后，独立 FSM 项只有迁移后数据。

| 场景 | P50 | P99 | Arena 净消耗 | 峰值 B | 分配 | 重分配 | 释放 |
|---|---:|---:|---:|---:|---:|---:|---:|
| fsm-balance | 83 | 209 | 160 | 224 | 0 | 0 | 0 |
| fsm-spot | 125 | 1083 | 600 | 792 | 0 | 0 | 0 |
| fsm-perp | 84 | 1125 | 600 | 696 | 0 | 0 | 0 |
| deposit-first | 208 → 125 | 1334 → 625 | 160 → 160 | 224 | 0 | 0 | 0 |
| deposit-steady | 125 → 83 | 167 → 750 | 0 → 224 | 224 | 0 | 0 | 0 |
| deposit-executor | 166 → 84 | 208 → 792 | 0 → 224 | 224 | 0 | 0 | 0 |
| settle-first | 792 → 541 | 2625 → 1625 | 4224 → 1136 | 1200 | 0 | 0 | 0 |
| settle-steady | 458 → 458 | 542 → 1542 | 0 → 1200 | 1200 | 0 | 0 | 0 |
| settle-executor | 417 → 459 | 541 → 1542 | 0 → 1200 | 1200 | 0 | 0 | 0 |
| place-first | 1333 → 875 | 2666 → 2292 | 6400 → 4072 | 4136 | 5/3780 | 0 | 5/3780 |
| place-steady | 1083 → 917 | 3000 → 2208 | 6400 → 4072 | 4072 | 5/3780 | 0 | 5/3780 |
| place-executor | 1000 → 917 | 2583 → 2417 | 6400 → 4072 | 4072 | 7/7396 | 0 | 7/7396 |
| block | 4291 → 4291 | 5417 → 5542 | 13472 → 8208 | 8272 | 51/55468 | 3/2136 | 51/57604 |

本地单轮结果受调度和时钟精度影响。充值与结算的稳态 P99 上升。固定结果复用时仍需为每次迁移创建事件。Block 净消耗从 13,472 降至 8,208 字节。

