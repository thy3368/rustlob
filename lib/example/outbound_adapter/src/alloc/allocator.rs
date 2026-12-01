//! Nightly `Allocator` API 的简单示例实现。
//!
//! [`FixedPool`] 是单线程、单调增长的固定容量内存池。单次释放不会回收空间，
//! 所有内存随池本身一起释放；容量不足时返回 [`AllocError`]，不会回退到全局分配器。

use std::alloc::{AllocError, Allocator, Layout};
use std::cell::{Cell, UnsafeCell};
use std::marker::PhantomData;
use std::ptr::{self, NonNull};
use std::rc::Rc;

/// 固定容量、单线程专用的单调分配池。
///
/// 该类型刻意不实现 `Send` 和 `Sync`。分配得到的对象必须在池销毁前释放，且池销毁前
/// 不得再使用由它返回的任何指针。
pub struct FixedPool<const N: usize> {
    buffer: Box<UnsafeCell<[u8; N]>>,
    next: Cell<usize>,
    _not_send_or_sync: PhantomData<Rc<()>>,
}

impl<const N: usize> FixedPool<N> {
    /// 创建一个尚未发生分配的固定池。
    #[must_use]
    pub fn new() -> Self {
        Self {
            // 固定缓冲区只在建池时分配一次，装箱保证池移动后缓冲区地址仍然稳定。
            buffer: Box::new(UnsafeCell::new([0; N])),
            next: Cell::new(0),
            _not_send_or_sync: PhantomData,
        }
    }

    /// 返回已经被分配器占用的字节数（包含对齐填充）。
    #[must_use]
    pub fn used(&self) -> usize {
        self.next.get()
    }

    fn allocate_layout(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
        if layout.size() == 0 {
            let pointer = NonNull::new(layout.align() as *mut u8).ok_or(AllocError)?;
            return Ok(NonNull::slice_from_raw_parts(pointer, 0));
        }

        let base = self.buffer.get().cast::<u8>() as usize;
        let current = base.checked_add(self.next.get()).ok_or(AllocError)?;
        let align_mask = layout.align() - 1;
        let aligned = current.checked_add(align_mask).ok_or(AllocError)? & !align_mask;
        let padding = aligned - current;

        let start = self.next.get().checked_add(padding).ok_or(AllocError)?;
        let end = start.checked_add(layout.size()).ok_or(AllocError)?;
        if end > N {
            return Err(AllocError);
        }

        self.next.set(end);
        // SAFETY: `start < end <= N`，因此指针位于池的缓冲区内；上面的绝对地址
        // 对齐计算保证它满足 `layout.align()`。单调递增的 `next` 保证区域不重叠。
        let pointer = unsafe { NonNull::new_unchecked(self.buffer.get().cast::<u8>().add(start)) };
        Ok(NonNull::slice_from_raw_parts(pointer, layout.size()))
    }
}

impl<const N: usize> Default for FixedPool<N> {
    fn default() -> Self {
        Self::new()
    }
}

// SAFETY: 每次非零分配都返回池内一段满足 Layout 且互不重叠的区域。零大小分配返回
// 满足对齐的非空悬空指针。缓冲区装箱后地址稳定，并通过 Rc 标记禁止跨线程移动/共享。
unsafe impl<const N: usize> Allocator for FixedPool<N> {
    fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
        self.allocate_layout(layout)
    }

    unsafe fn deallocate(&self, _ptr: NonNull<u8>, _layout: Layout) {
        // 单调分配器不回收单个对象；池销毁时统一释放其内联缓冲区。
    }

    unsafe fn grow(
        &self,
        ptr: NonNull<u8>,
        old_layout: Layout,
        new_layout: Layout,
    ) -> Result<NonNull<[u8]>, AllocError> {
        let new_allocation = self.allocate_layout(new_layout)?;
        // SAFETY: `Allocator::grow` 的调用约定保证 `ptr` 对应 `old_layout` 的有效分配，
        // 且 `new_layout.size() >= old_layout.size()`。新区域来自单调池，不与旧区域重叠。
        unsafe {
            ptr::copy_nonoverlapping(
                ptr.as_ptr(),
                new_allocation.as_ptr().cast::<u8>(),
                old_layout.size(),
            );
        }
        Ok(new_allocation)
    }
}

#[cfg(test)]
mod tests {
    use std::alloc::{Allocator, Layout};
    use std::cell::Cell;

    use bumpalo::Bump;

    use super::FixedPool;

    #[test]
    fn bump_supports_vec_growth_and_box_drop() {
        struct DropFlag<'a>(&'a Cell<bool>);
        impl Drop for DropFlag<'_> {
            fn drop(&mut self) {
                self.0.set(true);
            }
        }

        let bump = Bump::new();
        let mut values = Vec::new_in(&bump);
        for value in 0..32 {
            values.push(value);
        }
        assert_eq!(values, (0..32).collect::<Vec<_>>());
        assert!(values.capacity() >= 32);

        let dropped = Cell::new(false);
        {
            let value = Box::new_in(DropFlag(&dropped), &bump);
            assert!(!value.0.get());
        }
        assert!(dropped.get());
    }

    #[test]
    fn fixed_pool_supports_vec_box_alignment_and_growth() {
        // Vec 扩容时旧区域不回收，因此测试池需容纳历次容量与后续对齐分配。
        let pool = FixedPool::<4096>::new();
        let mut values = Vec::new_in(&pool);
        for value in 0_u64..40 {
            values.push(value);
        }
        assert_eq!(values.as_slice(), (0_u64..40).collect::<Vec<_>>());

        let value = Box::new_in(0xfeed_beef_u64, &pool);
        assert_eq!(*value, 0xfeed_beef_u64);

        let aligned = pool
            .allocate(Layout::from_size_align(16, 64).unwrap())
            .unwrap();
        assert_eq!(aligned.as_ptr().cast::<u8>() as usize % 64, 0);
        assert!(pool.used() > 0);
    }

    #[test]
    fn fixed_pool_reports_exhaustion_without_panicking() {
        let pool = FixedPool::<16>::new();
        assert!(
            pool.allocate(Layout::from_size_align(16, 1).unwrap())
                .is_ok()
        );
        assert!(
            pool.allocate(Layout::from_size_align(1, 1).unwrap())
                .is_err()
        );
    }

    #[test]
    fn fixed_pool_supports_zero_sized_and_variously_aligned_layouts() {
        let pool = FixedPool::<512>::new();
        for align in [1, 2, 4, 8, 16, 32, 64, 128] {
            let zero = pool
                .allocate(Layout::from_size_align(0, align).unwrap())
                .unwrap();
            assert_eq!(zero.as_ptr().cast::<u8>() as usize % align, 0);

            let allocation = pool
                .allocate(Layout::from_size_align(3, align).unwrap())
                .unwrap();
            assert_eq!(allocation.as_ptr().cast::<u8>() as usize % align, 0);
        }
    }
}
