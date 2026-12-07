# macOS 高精度计时示例

这个示例为 Intel Mac 和 Apple Silicon 提供相同的测量流程，且不依赖第三方 crate。

- `x86_64`：起点使用 `LFENCE + RDTSC`，终点使用 `RDTSCP + LFENCE`，结果单位为 TSC ticks，不能直接当成纳秒。
- `aarch64`：调用 `mach_continuous_time()`，并使用 `mach_timebase_info()` 将 tick 换算为纳秒。
- 两种后端都进行预热、重复采样、空测开销扣除，并报告中位数。
- `Instant` 覆盖同一段工作负载，用于交叉检查耗时趋势和数量级。
- `black_box` 和 `#[inline(never)]` 用于避免 release 优化删除被测计算。

## 编译运行

```bash
cd /Users/hongyaotang/src/rustlob/lib/common/high_precision_timer
rustc -O main.rs -o high_precision_timer
./high_precision_timer
```

运行单元测试：

```bash
rustc --test main.rs -o high_precision_timer_tests
./high_precision_timer_tests
```

程序默认测量 `10,000`、`100,000` 和 `1,000,000` 次迭代。工作量增加十倍时，扣除空测开销后的中位数应大致同比增长。微基准仍可能受到调度、温度、节能策略和其他系统负载影响。

业务超时和通用计时应继续优先使用 `std::time::Instant`。该示例的 TSC 路径只用于 Intel Mac 微基准。
