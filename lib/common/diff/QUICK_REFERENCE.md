# Created 事件重构 - 快速参考

## 核心概念（60 秒快速理解）

```
Created Event = 包含初始字段信息的 ChangeLogEntry
重构 = 从事件的字段信息构建新实体实例

Input:  ChangeLogEntry::Created { fields: [id, symbol, price, ...] }
Output: Order { id: 1, symbol: "BTCUSDT", price: 50000.0, ... }
```

## 高级：手动控制和自定义

如果需要自定义重构逻辑或处理特殊类型，可使用底层 API：

```rust
use diff::reconstruct_from_created;

// 使用闭包进行自定义构造
let order = reconstruct_from_created::<Order, _>(&event, |fields| {
    Ok(Order {
        id: fields.get("id")?.parse().ok()?,
        symbol: fields.get("symbol")?.trim_matches('"').to_string(),
        price: fields.get("price")?.parse().ok()?,
        quantity: fields.get("quantity")?.parse().ok()?,
        status: fields.get("status")?.trim_matches('"').to_string(),
    })
})?;
```

## 三个必知的辅助函数

### 1. 提取字段
```rust
let fields = extract_fields_from_created_event(&event)?;
// Result: HashMap<String, String>
// 例：{"id" -> "1", "symbol" -> "\"BTCUSDT\""}
```

### 2. 解析字段值
```rust
parse_field_value("42", "u64")?;        // ✓
parse_field_value("3.14", "f64")?;      // ✓
parse_field_value("\"hello\"", "string")?;  // ✓ 自动去掉引号
```

### 3. 通用重构
```rust
reconstruct_from_created::<T, _>(&event, |fields| {
    // 你的构造逻辑
    Ok(T { /* ... */ })
})?
```

## 字段值格式速查表

| 类型 | new_value 示例 | 自动处理 | 备注 |
|------|-----------------|---------|------|
| u64 | `"42"` | ✅ | 直接使用 |
| i64 | `"-100"` | ✅ | 直接使用 |
| f64 | `"3.14"` | ✅ | 直接使用 |
| bool | `"true"` | ✅ | 直接使用 |
| String | `"\"hello\""` | ✅ | **自动去掉引号** |

## 错误处理

```rust
match Order::from_created_event(&event) {
    Ok(order) => { /* 重构成功 */ }
    Err(EntityError::EntityTypeMismatch { .. }) => { /* 类型不匹配 */ }
    Err(EntityError::FieldParseError { field, reason }) => {
        eprintln!("Failed to parse field '{}': {}", field, reason);
    }
    Err(e) => { /* 其他错误 */ }
}
```

## 手动实现 `FromCreatedEvent` Trait

按业务字段实现重构逻辑。

```rust
use diff::FromCreatedEvent;

impl FromCreatedEvent for MyType {
    fn from_created_event(entry: &ChangeLogEntry) -> Result<Self, EntityError> {
        let fields = extract_fields_from_created_event(entry)?;
        Self::from_field_map(&fields)
    }

    fn from_field_map(fields: &HashMap<String, String>)
        -> Result<Self, EntityError>
    {
        // 你的自定义逻辑
        Ok(Self { /* ... */ })
    }
}

// 使用
let obj = MyType::from_created_event(&event)?;
```
