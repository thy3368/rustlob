#![expect(
    clippy::disallowed_methods,
    clippy::indexing_slicing,
    reason = "网关 JSON 宏内部使用 unwrap，Value 只读索引缺失返回 Null，写入限于已构造的对象"
)]
mod event_source;
pub use event_source::HotStuffEventsSource;
