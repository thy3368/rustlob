#![cfg_attr(feature = "allocator-aware-experiment", feature(allocator_api))]

#[cfg(feature = "allocator-aware-experiment")]
pub mod allocator_aware;
pub mod entity;
mod support;

pub use common_entity::{DomainReadSnapshot, ReadModel};
pub use entity::common::PartyId;
pub use entity::*;
