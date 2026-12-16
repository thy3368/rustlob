//! 测试与压测使用的线程级分配计数探针。

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

/// 当前线程的全局分配器调用统计。扩容只计新增字节，缩容计零。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AllocationStats {
    pub alloc_count: u64,
    pub alloc_bytes: u64,
    pub realloc_count: u64,
    pub realloc_bytes: u64,
    pub dealloc_count: u64,
    pub dealloc_bytes: u64,
}

// 单一 TLS 地址，分配器只读写本次操作对应的两个计数器。
struct ThreadState {
    depth: Cell<u32>,
    active: Cell<u32>,
    alloc_count: Cell<u64>,
    alloc_bytes: Cell<u64>,
    realloc_count: Cell<u64>,
    realloc_bytes: Cell<u64>,
    dealloc_count: Cell<u64>,
    dealloc_bytes: Cell<u64>,
}

thread_local! {
    static STATE: ThreadState = const { ThreadState {
        depth: Cell::new(0), active: Cell::new(0),
        alloc_count: Cell::new(0),
        alloc_bytes: Cell::new(0),
        realloc_count: Cell::new(0),
        realloc_bytes: Cell::new(0),
        dealloc_count: Cell::new(0),
        dealloc_bytes: Cell::new(0),
    }};
}

#[inline]
fn record(select: impl FnOnce(&ThreadState) -> (&Cell<u64>, &Cell<u64>), bytes: usize) {
    STATE.with(|s| {
        if s.depth.get() != 0 {
            let (count, size) = select(s);
            count.set(count.get().saturating_add(1));
            size.set(size.get().saturating_add(bytes as u64));
        }
    });
}

/// 可安装为测试目标全局分配器的计数包装器。
pub struct Guard;

#[cfg(all(test, feature = "allocation-contract"))]
#[global_allocator]
static TEST_GLOBAL_ALLOCATOR: Guard = Guard;

// SAFETY: `Guard` delegates every allocation operation to `System` with the original pointer and
// layout contract; thread-local accounting does not alter allocation results or ownership.
unsafe impl GlobalAlloc for Guard {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record(|s| (&s.alloc_count, &s.alloc_bytes), layout.size());

        // SAFETY: `layout` 由 `GlobalAlloc::alloc` 的调用方保证有效，并原样转交系统分配器。
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record(|s| (&s.alloc_count, &s.alloc_bytes), layout.size());
        // SAFETY: 原样转发调用方保证有效的非零布局，由 System 完成清零。
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        record(|s| (&s.dealloc_count, &s.dealloc_bytes), layout.size());
        // SAFETY: `ptr` 和 `layout` 来自此前对同一系统分配器的成功分配。
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        record(
            |s| (&s.realloc_count, &s.realloc_bytes),
            new_size.saturating_sub(layout.size()),
        );

        // SAFETY: `ptr` 和 `layout` 来自此前对同一系统分配器的成功分配，`new_size`
        // 满足 `GlobalAlloc::realloc` 的调用约束。
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

/// 开启分配统计，可嵌套，已有计数保留。
pub fn enable() {
    STATE.with(|s| s.depth.set(s.depth.get().saturating_add(1)));
}

/// 关闭一层手动统计，不能关闭活动探针。
pub fn disable() {
    STATE.with(|s| {
        s.depth
            .set(s.depth.get().saturating_sub(1).max(s.active.get()))
    });
}

/// 返回当前线程是否已开启分配统计。
pub fn is_enabled() -> bool {
    STATE.with(|s| s.depth.get() != 0)
}

/// 清空分配次数和分配字节数。
pub fn reset() {
    STATE.with(|s| {
        assert_eq!(s.active.get(), 0, "活动测量期间禁止 reset");
        s.alloc_count.set(0);
        s.alloc_bytes.set(0);
        s.realloc_count.set(0);
        s.realloc_bytes.set(0);
        s.dealloc_count.set(0);
        s.dealloc_bytes.set(0);
    });
}

/// 分别返回分配、重分配、释放的计数。
pub fn detailed_snapshot() -> AllocationStats {
    STATE.with(|s| AllocationStats {
        alloc_count: s.alloc_count.get(),
        alloc_bytes: s.alloc_bytes.get(),
        realloc_count: s.realloc_count.get(),
        realloc_bytes: s.realloc_bytes.get(),
        dealloc_count: s.dealloc_count.get(),
        dealloc_bytes: s.dealloc_bytes.get(),
    })
}

/// 返回 `(分配或重分配次数, 新增字节数)` 快照。
pub fn snapshot() -> (u64, u64) {
    let s = detailed_snapshot();
    (s.allocation_count(), s.allocation_bytes())
}

/// 仅在当前线程已开启统计时返回快照。
pub fn snapshot_if_enabled() -> Option<(u64, u64)> {
    is_enabled().then(snapshot)
}

/// 检查受检方法调用前后的分配计数是否保持不变。
pub fn assert_unchanged(method: &str, before: Option<(u64, u64)>) {
    let Some((before_count, before_bytes)) = before else {
        return;
    };
    let (after_count, after_bytes) = snapshot();
    let allocation_count = increment(after_count, before_count);
    let allocation_bytes = increment(after_bytes, before_bytes);
    assert_eq!(
        (allocation_count, allocation_bytes),
        (0, 0),
        "{method} 违反零分配契约：发生 {allocation_count} 次堆分配或重分配，共新增 {allocation_bytes} 字节"
    );
}

// 饱和后无法证明没有新请求，保留 MAX 作为未知增量，契约检查保守失败。
#[inline]
fn increment(after: u64, before: u64) -> u64 {
    if after == u64::MAX {
        u64::MAX
    } else {
        assert!(after >= before, "分配计数器回退");
        after.saturating_sub(before)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AllocationViolation {
    #[error("发生堆分配 {0:?}")]
    Allocations(AllocationStats),
    #[error("发生堆重分配 {0:?}")]
    Reallocations(AllocationStats),
    #[error("发生堆释放 {0:?}")]
    Deallocations(AllocationStats),
    #[error("发生堆活动 {0:?}")]
    HeapActivity(AllocationStats),
}

impl AllocationStats {
    /// 同一线程、同一轮统计的增量。回退会 panic，饱和字段返回 MAX。
    pub fn delta(self, before: Self) -> Self {
        Self {
            alloc_count: increment(self.alloc_count, before.alloc_count),
            alloc_bytes: increment(self.alloc_bytes, before.alloc_bytes),
            realloc_count: increment(self.realloc_count, before.realloc_count),
            realloc_bytes: increment(self.realloc_bytes, before.realloc_bytes),
            dealloc_count: increment(self.dealloc_count, before.dealloc_count),
            dealloc_bytes: increment(self.dealloc_bytes, before.dealloc_bytes),
        }
    }

    pub fn allocation_count(self) -> u64 {
        self.alloc_count.saturating_add(self.realloc_count)
    }
    pub fn allocation_bytes(self) -> u64 {
        self.alloc_bytes.saturating_add(self.realloc_bytes)
    }
    pub fn is_zero(self) -> bool {
        self == Self::default()
    }

    pub fn check_zero_allocations(self) -> Result<(), AllocationViolation> {
        if self.alloc_count | self.alloc_bytes != 0 {
            return Err(AllocationViolation::Allocations(self));
        }
        Ok(())
    }
    pub fn check_zero_reallocations(self) -> Result<(), AllocationViolation> {
        if self.realloc_count | self.realloc_bytes != 0 {
            return Err(AllocationViolation::Reallocations(self));
        }
        Ok(())
    }
    pub fn check_zero_deallocations(self) -> Result<(), AllocationViolation> {
        if self.dealloc_count | self.dealloc_bytes != 0 {
            return Err(AllocationViolation::Deallocations(self));
        }
        Ok(())
    }
    pub fn check_zero_heap_activity(self) -> Result<(), AllocationViolation> {
        if !self.is_zero() {
            return Err(AllocationViolation::HeapActivity(self));
        }
        Ok(())
    }
}

struct AllocationScope {
    before: AllocationStats,
    depth: u32,
    // TLS 只能由创建作用域的线程恢复。
    _local: std::marker::PhantomData<*mut ()>,
}

impl AllocationScope {
    fn enter() -> Self {
        let scope = Self {
            before: detailed_snapshot(),
            depth: STATE.with(|s| s.depth.get()),
            _local: std::marker::PhantomData,
        };
        STATE.with(|s| s.active.set(s.active.get().saturating_add(1)));
        enable();
        scope
    }

    fn stats(&self) -> AllocationStats {
        detailed_snapshot().delta(self.before)
    }
}

impl Drop for AllocationScope {
    fn drop(&mut self) {
        STATE.with(|s| {
            s.depth.set(self.depth);
            s.active.set(s.active.get().saturating_sub(1));
        });
    }
}

/// 自动启停的线程级探针。外层包含内层活动，业务错误原样返回。
pub struct AllocationProbe;

impl AllocationProbe {
    /// 在预热前通过一次可观察的分配和释放验证全局分配器安装。
    pub fn assert_installed() {
        let (_, stats) = Self::measure(|| {
            drop(std::hint::black_box(Box::new(std::hint::black_box(1_u64))));
        });
        assert!(
            stats.alloc_count > 0 && stats.dealloc_count > 0,
            "请安装 Guard 全局分配器"
        );
    }

    #[inline]
    pub fn measure<T>(operation: impl FnOnce() -> T) -> (T, AllocationStats) {
        let scope = AllocationScope::enter();
        (operation(), scope.stats())
    }
}

// 导出宏需要跨 crate 构造守卫。Drop 覆盖 return、? 和 break。
#[doc(hidden)]
pub struct AllocationAssertion {
    scope: AllocationScope,
    strict: bool,
}

impl AllocationAssertion {
    #[must_use]
    pub fn enter(strict: bool) -> Self {
        Self {
            scope: AllocationScope::enter(),
            strict,
        }
    }
}

impl Drop for AllocationAssertion {
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        let stats = self.scope.stats();
        let result = if self.strict {
            stats.check_zero_heap_activity()
        } else {
            stats
                .check_zero_allocations()
                .and_then(|()| stats.check_zero_reallocations())
        };
        assert_eq!(result, Ok(()), "违反堆活动契约");
    }
}

/// 断言当前线程没有分配或重分配，允许释放。
#[macro_export]
macro_rules! assert_zero_alloc {
    ($($body:tt)*) => {{
        let _guard = $crate::harness::alloc_guard::AllocationAssertion::enter(false);
        { $($body)* }
    }};
}

/// 断言当前线程没有分配、重分配或释放。
#[macro_export]
macro_rules! assert_zero_heap_activity {
    ($($body:tt)*) => {{
        let _guard = $crate::harness::alloc_guard::AllocationAssertion::enter(true);
        { $($body)* }
    }};
}
