pub mod common_entity {
    pub use example_core_entity::entity::*;
}
pub use entity::OrderSide as HyperliquidPerpOrderSide;
pub use example_core_entity as entity;
pub use example_core_entity::*;

mod support;
pub mod use_case;

pub use use_case::*;

#[cfg(all(test, feature = "allocation-contract"))]
#[global_allocator]
static ALLOCATION_CONTRACT_ALLOCATOR: ::common_entity::harness::alloc_guard::Guard =
    ::common_entity::harness::alloc_guard::Guard;
