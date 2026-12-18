#![expect(
    clippy::disallowed_methods,
    clippy::indexing_slicing,
    reason = "网关 JSON 宏内部使用 unwrap，Value 只读索引缺失返回 Null，写入限于已构造的对象"
)]
mod authorization;
mod command_mapper;
mod executor;
pub(super) mod receipt_mapper;
pub use executor::HotStuffExchangeExecutor;
