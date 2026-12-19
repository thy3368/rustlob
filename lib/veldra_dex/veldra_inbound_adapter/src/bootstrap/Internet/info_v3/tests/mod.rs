#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "仅测试向量生成、断言和文件读取"
)]
mod compatibility;
mod differential;
mod golden;
mod validation;
