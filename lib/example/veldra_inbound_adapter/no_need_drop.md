拆成三块说：**“纯值”是什么 → `needs_drop` 是什么 → 为什么要在 Entity 层拿它当断言。**

## 1. “纯值”是什么

指这个类型**就是一堆字节，没有“外部资源”的句柄**。它的数据全在自身内存里，不指向堆、不持有文件描述符、不持锁。

```rust
// 纯值：数据就在自己身体里
pub struct Order { price: u64, qty: u64, side: Side }   // 24 字节，全是数

// 非纯值：身体里只有个“指针”，真东西在堆上
pub struct BadOrder { id: String, tags: Vec<String> }  // 控制块在栈，数据在堆
```

`Order` 是纯值——它销毁时，除了把这 24 字节擦掉，没别的事要做。`BadOrder` 不是——`String`/`Vec` 销毁时得**去堆上把那块内存还回去**。

## 2. `needs_drop` 是什么

标准库有个函数：**`std::mem::needs_drop::<T>()`**，编译期就能算出“类型 `T` 销毁时要不要干额外的事”。

- `Order` → `needs_drop() == false`。销毁就是擦字节，啥也不用做。
- `String` → `needs_drop() == true`。销毁要跑 `Drop`，把堆内存 free 掉。
- 哪怕 `struct S { x: String }` → 也是 `true`，只要**字段里有一个**要 drop，整个类型就要 drop。

简单记：`needs_drop == false` 约等于“这个类型不拥有任何堆资源”。

## 3. “过 needs_drop 断言”是什么意思

在代码里写一条编译期检查，**把“Entity 必须是纯值”这条规矩钉死在类型系统上**：

```rust
// domain crate
pub struct Order  { price: u64, qty: u64, side: Side }
pub struct Trade  { price: u64, qty: u64, ts: u64 }
pub struct Level  { price: u64, total_qty: u64 }

// 编译期断言：Entity 必须纯值，谁加个 String/Vec 进来直接编译失败
const _: () = assert!(!needs_drop::<Order>());
const _: () = assert!(!needs_drop::<Trade>());
const _: () = assert!(!needs_drop::<Level>());
```

`const _: () = assert!(...)` 是 Rust 的**编译期断言写法**：条件为假，编译直接报错，根本编不出二进制。

**效果**：半年后有个同事给 `Order` 加了个 `note: String` 字段，这行断言立刻炸，CI 直接红。他要么把字段改成定长数组，要么得来改这条断言（改的时候就得想清楚“为什么 Entity 开始碰堆了”）。

## 为什么 Entity 层要有这条

把前面几轮的线索串起来：

| 目标 | 靠什么保证 |
|---|---|
| Entity 零分配 | 纯值 → 构造不 malloc |
| arena 里能安全放 | `bump.alloc(Order)` 不跑 Drop，纯值不 leak |
| reset 整块清不漏 | 纯值没有堆资源要还 |
| 缓存友好、可预测 | 大小编译期固定 |

`needs_drop` 断言就是**把“Entity 是纯值”这条架构约定，从“口头规范”升级成“编译器强制”**。靠人写代码时会忘，编译器不会。

## 对照：Use Case 层就**不**加这条

Use Case 要编排流程，需要 `Vec<Trade>`、arena 里的 `String`，它**本来就是 `needs_drop == true`**。所以断言只加在 Entity 层——这正是上一轮说的“Entity 零分配、Use Case 受控分配”在代码里的体现。

## 一句大白话

> “Entity 层纯值（过 needs_drop 断言）” = **Entity 只能是‘裸数据’，不许持有堆资源；并且写一条编译期检查，谁破坏了这条规矩，代码直接编译不过。**

---

要我把这个落成一小段可跑代码吗：一个纯值 `Order`（过断言）+ 一个故意加了 `String` 的 `BadOrder`（让你亲眼看到断言在编译期炸掉），再配 `bump.alloc` 下“纯值不 leak、`String` leak”的对照测试？