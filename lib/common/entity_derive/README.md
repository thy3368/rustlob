# Entity 的 V7 字段写入

`entity` 同时导出同名 trait 和派生宏。派生宏为具名结构体生成 `write_fields`，业务实体自行实现身份、状态迁移和回放。

```rust
#[derive(entity::Entity)]
struct Quote {
    #[v7(id = 1, codec = "u64")]
    id: u64,
    #[v7(id = 7, codec = "i64", optional)]
    price: Option<i64>,
    #[v7(id = 11, codec = "u128", encode = pack)]
    key: [u8; 16],
    #[v7(skip)]
    cache: usize,
}

fn pack(key: &[u8; 16]) -> u128 {
    u128::from_be_bytes(*key)
}
```

创建时调用 `self.write_fields(None, event)`，写入全部已声明字段，包括空值。更新时由 `FsmKernel::write_changes` 调用 `after.write_fields(Some(self), event)`，只追加前后值不同的字段。调用方负责事件头、版本、字段容量和载荷容量。写入失败时应丢弃本次输出，复用前清空字段。

- 每个 ID 必须是唯一的非零 `u16` 字面量。按 ID 升序写入，调整声明顺序不会改变事件布局。
- 支持 `bool`、`u32`、`u64`、`u128`、`i32`、`i64`、`i128`、`str` 和 `bytes`。`enum_u32` 将无数据枚举转为稳定的数值编码。
- `optional` 对应 `Option<T>`。自定义 `encode` 函数接收 `&T`，返回 codec 所需的值或借用。字段比较发生在编码前。
- 聚合字段可重复标注不同 ID，用 `path = "symbol.base"` 选择嵌套字段。用 `getter = order_price` 选取无参方法的返回值。
- 依赖重命名后，在结构体上指定 `#[v7(crate_path = common_entity)]`。
- 完整示例见 [SpotOrderV7](../../example/entity/src/entity/spot/spot_order_v7.rs) 和 [编码测试](../entity/tests/derive_v7.rs)。
