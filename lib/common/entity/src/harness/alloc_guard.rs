//! 测试与压测使用的进程级分配计数探针。

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicU64, Ordering};

static ALLOCATION_BYTES: AtomicU64 = AtomicU64::new(0);
static ALLOCATION_COUNT: AtomicU64 = AtomicU64::new(0);
static ENABLED: AtomicU64 = AtomicU64::new(0);

/// 可安装为测试目标全局分配器的计数包装器。
pub struct Guard;

// SAFETY: `Guard` delegates every allocation operation to `System` with the original pointer and
// layout contract; atomic accounting does not alter allocation results or ownership.
unsafe impl GlobalAlloc for Guard {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if ENABLED.load(Ordering::Relaxed) == 1 {
            ALLOCATION_COUNT.fetch_add(1, Ordering::Relaxed);
            ALLOCATION_BYTES.fetch_add(layout.size() as u64, Ordering::Relaxed);
        }

        // SAFETY: `layout` 由 `GlobalAlloc::alloc` 的调用方保证有效，并原样转交系统分配器。
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` 和 `layout` 来自此前对同一系统分配器的成功分配。
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if ENABLED.load(Ordering::Relaxed) == 1 {
            ALLOCATION_COUNT.fetch_add(1, Ordering::Relaxed);
            ALLOCATION_BYTES.fetch_add(
                new_size.saturating_sub(layout.size()) as u64,
                Ordering::Relaxed,
            );
        }

        // SAFETY: `ptr` 和 `layout` 来自此前对同一系统分配器的成功分配，`new_size`
        // 满足 `GlobalAlloc::realloc` 的调用约束。
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

/// 开启分配统计，并清空此前计数。
pub fn enable() {
    ENABLED.store(1, Ordering::Relaxed);
    reset();
}

/// 关闭分配统计。
pub fn disable() {
    ENABLED.store(0, Ordering::Relaxed);
}

/// 清空分配次数和分配字节数。
pub fn reset() {
    ALLOCATION_COUNT.store(0, Ordering::Relaxed);
    ALLOCATION_BYTES.store(0, Ordering::Relaxed);
}

/// 返回 `(分配或重分配次数, 新增字节数)` 快照。
pub fn snapshot() -> (u64, u64) {
    (
        ALLOCATION_COUNT.load(Ordering::Relaxed),
        ALLOCATION_BYTES.load(Ordering::Relaxed),
    )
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
