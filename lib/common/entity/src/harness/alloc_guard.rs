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

thread_local! {
    static ENABLE_DEPTH: Cell<u32> = const { Cell::new(0) };
    static STATS: Cell<AllocationStats> = const { Cell::new(AllocationStats {
        alloc_count: 0, alloc_bytes: 0, realloc_count: 0, realloc_bytes: 0,
        dealloc_count: 0, dealloc_bytes: 0,
    }) };
}

fn record(update: impl FnOnce(&mut AllocationStats)) {
    if is_enabled() {
        let mut stats = STATS.get();
        update(&mut stats);
        STATS.set(stats);
    }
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
        record(|s| {
            s.alloc_count = s.alloc_count.saturating_add(1);
            s.alloc_bytes = s.alloc_bytes.saturating_add(layout.size() as u64);
        });

        // SAFETY: `layout` 由 `GlobalAlloc::alloc` 的调用方保证有效，并原样转交系统分配器。
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        record(|s| {
            s.dealloc_count = s.dealloc_count.saturating_add(1);
            s.dealloc_bytes = s.dealloc_bytes.saturating_add(layout.size() as u64);
        });
        // SAFETY: `ptr` 和 `layout` 来自此前对同一系统分配器的成功分配。
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        record(|s| {
            s.realloc_count = s.realloc_count.saturating_add(1);
            s.realloc_bytes = s
                .realloc_bytes
                .saturating_add(new_size.saturating_sub(layout.size()) as u64);
        });

        // SAFETY: `ptr` 和 `layout` 来自此前对同一系统分配器的成功分配，`new_size`
        // 满足 `GlobalAlloc::realloc` 的调用约束。
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

/// 开启分配统计，可嵌套，已有计数保留。
pub fn enable() {
    ENABLE_DEPTH.set(ENABLE_DEPTH.get().saturating_add(1));
}

/// 关闭分配统计。
pub fn disable() {
    ENABLE_DEPTH.set(ENABLE_DEPTH.get().saturating_sub(1));
}

/// 返回当前线程是否已开启分配统计。
pub fn is_enabled() -> bool {
    ENABLE_DEPTH.get() != 0
}

/// 清空分配次数和分配字节数。
pub fn reset() {
    STATS.set(AllocationStats::default());
}

/// 分别返回分配、重分配、释放的计数。
pub fn detailed_snapshot() -> AllocationStats {
    STATS.get()
}

/// 返回 `(分配或重分配次数, 新增字节数)` 快照。
pub fn snapshot() -> (u64, u64) {
    let s = detailed_snapshot();
    (
        s.alloc_count.saturating_add(s.realloc_count),
        s.alloc_bytes.saturating_add(s.realloc_bytes),
    )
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
    let allocation_count = after_count.saturating_sub(before_count);
    let allocation_bytes = after_bytes.saturating_sub(before_bytes);
    assert_eq!(
        allocation_count, 0,
        "{method} 违反零分配契约：发生 {allocation_count} 次堆分配或重分配，共新增 {allocation_bytes} 字节"
    );
}

/// 断言代码块执行期间没有发生堆分配，并保留代码块返回值。
#[macro_export]
macro_rules! assert_zero_alloc {
    ($($body:tt)*) => {{
        $crate::harness::alloc_guard::reset();
        let result = { $($body)* };
        let (allocation_count, allocation_bytes) =
            $crate::harness::alloc_guard::snapshot();
        assert_eq!(
            allocation_count,
            0,
            "检测到 {allocation_count} 次堆分配或重分配，共新增 {allocation_bytes} 字节"
        );
        result
    }};
}
