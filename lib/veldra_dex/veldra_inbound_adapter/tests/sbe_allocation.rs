#![allow(clippy::expect_used)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use example_veldra_inbound_adapter::bootstrap::Internet::exchange_v3::CommonRequestView;
use example_veldra_inbound_adapter::bootstrap::co_lo::trade::sbe::generated::RequestTemplate;
use example_veldra_inbound_adapter::bootstrap::co_lo::trade::sbe::{
    encode_request, handle_sbe_request,
};

struct CountingAllocator;

static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: `System` receives the same valid layout supplied by the allocator caller.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: `pointer` and `layout` came from the matching `System::alloc` call.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static GLOBAL_ALLOCATOR: CountingAllocator = CountingAllocator;

fn common() -> CommonRequestView<'static> {
    CommonRequestView {
        nonce: 1,
        signature_r: "0x1111111111111111111111111111111111111111111111111111111111111111",
        signature_s: "0x2222222222222222222222222222222222222222222222222222222222222222",
        signature_v: 27,
        vault_address: None,
        expires_after: None,
    }
}

fn assert_handler_allocations(template: RequestTemplate, count: u32) {
    let encoded = encode_request(template, common(), count).expect("fixture encodes");
    ALLOCATIONS.store(0, Ordering::SeqCst);
    let outcome = handle_sbe_request(&encoded);
    let allocations = ALLOCATIONS.load(Ordering::SeqCst);
    assert!(outcome.is_ok());
    assert_eq!(allocations, 0);
}

#[test]
fn noop_and_large_order_batch_handler_paths_allocate_nothing() {
    assert_handler_allocations(RequestTemplate::Noop, 0);
    assert_handler_allocations(RequestTemplate::Order, 10_000);
}
