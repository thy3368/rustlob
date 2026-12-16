# 线程级堆活动契约

每个使用探针的测试或压测二进制安装一个全局分配器。先用已知分配验证安装，再预热业务、准备输入和输出缓冲区。公共库不改变生产环境的默认分配器。

```rust
use entity::harness::alloc_guard::{AllocationProbe, Guard};

#[global_allocator]
static GLOBAL: Guard = Guard;

#[test]
fn hot_path() {
    AllocationProbe::assert_installed();
    let value = entity::assert_zero_alloc!({ 20_u64 + 22 });
    assert_eq!(value, 42);
    entity::assert_zero_heap_activity!(std::hint::black_box(value));
}
```

两个宏自动开启统计并恢复原深度，保留返回值，提前 return、?、break 时仍检查，panic 展开时只恢复。普通宏禁止分配和重分配，严格宏还禁止释放。内层活动计入外层，已有统计保留。手动 enable 和 disable 仍可嵌套，不能关闭活动探针。测量中 reset 或快照回退会 panic。计数饱和时对应增量保留 u64::MAX，避免误判为零。

AllocationProbe::measure 仅调用闭包一次，业务返回 Err 时仍可读取统计。alloc 和 alloc_zeroed 记录请求字节，realloc 每次计数，只有扩容增加字节，dealloc 按原布局计量。统计包含失败请求。计数仅覆盖当前线程经 Guard 的调用，直接调用 System、FFI 内部分配和已预留 arena 内的子分配不在范围内。不要跨异步迁移或线程边界测量。

## 组合内核探针

macOS 内核统计为进程级，建议在独立进程中校准。下面的业务错误 E 需要实现 From<KernelError>，并能转换为外层错误。可在多次调用间复用已校准的探针。

```rust
use entity::harness::alloc_guard::AllocationProbe;
use entity::harness::kernel_guard::{KernelError, KernelProbe};

fn checked<T, E>(
    kernel: &KernelProbe,
    operation: impl FnOnce() -> Result<T, E>,
) -> Result<T, Box<dyn std::error::Error>>
where
    E: From<KernelError> + std::error::Error + 'static,
{
    let (result, heap) = AllocationProbe::measure(|| kernel.measure(operation));
    let (output, stats) = result?;
    heap.check_zero_heap_activity()?;
    stats.check_zero_syscalls()?;
    stats.check_zero_page_faults()?;
    Ok(output)
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    AllocationProbe::assert_installed();
    let kernel = KernelProbe::calibrate()?;
    checked(&kernel, || Ok::<_, KernelError>(()))
}
```

延迟敏感的压测分阶段采样。运行 `cargo run --release -p entity --example alloc_guard_profile`，参见[同机实测报告](alloc_guard_profile.md)。


## 性能契约

`performance-contract` 汇总 allocation、work、contention、copy 和 capacity 功能。默认编译去掉业务埋点。显式测量 API 始终可用，Linux PMU 需要独立的 `hardware-profile`。下游通过同名功能向上游传递。

- Work、Copy 和 Contention 在当前线程记录显式操作。嵌套测量的外层包含内层，业务错误照常返回。计数达到饱和后预算检查失败，退出活动作用域后可重置。
- Arena 的前后快照适用于连续使用周期。扩容时精确消耗不可用。重置在测量外执行。
- Capacity 对比最终容量，过程中的临时分配用 Allocation 单独检查。
- Latency 按最近秩计算分位数。批次分位数保存整批时间和操作数，便于精确均摊。内核和硬件采样应与计时分开。
- macOS 内核与调度采集为进程级。Linux 调度为线程级，迁移数依赖 perf 权限。Linux PMU 可能只支持部分事件，停调度的事件返回不可用。
- 只有已接入的业务操作才能使用零活动预算。当前撮合计数覆盖 maker 校验和候选遍历，V2 查询计数覆盖实际比较，V3/V4 编解码记录成功字节与显式 payload 复制。

场景和基线约定见仓库根目录的 `performance/`。
