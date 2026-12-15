# 零分配断言工具

`alloc_guard` 为测试和压测提供进程级分配计数。公共库只提供 `Guard` 和计数 API，
不会自行声明全局分配器。需要检测分配的测试目标必须自行安装，并确保一个测试二进制
中只有一个 `#[global_allocator]`。

```rust
use entity::harness::alloc_guard::{self, Guard};

#[global_allocator]
static GLOBAL: Guard = Guard;

#[test]
fn hot_path_is_allocation_free() {
    alloc_guard::enable();

    let value = entity::assert_zero_alloc!({
        let left = 20_u64;
        let right = 22_u64;
        left + right
    });

    alloc_guard::disable();
    assert_eq!(value, 42);
}
```

`assert_zero_alloc!` 会在执行代码块前清零计数，执行后检查 `alloc` 和 `realloc`，并
保留代码块返回值。`realloc` 的字节数只统计相对旧布局的净增量；缩容仍计一次调用，
但新增字节数为零。

使用时注意：

1. 在断言块外完成预分配、测试数据构造和首次懒初始化。
2. 调用方需要显式调用 `enable()`；完成后调用 `disable()`，避免污染测试退出阶段。
3. 分配计数是进程级共享状态。相关测试应放在独立集成测试目标中，避免并行测试相互干扰。
