use bumpalo::Bump;

/// 创建使用 arena 分配元素存储空间的示例向量。
///
/// 返回值持有对 `Bump` 的 allocator 引用，因此不能逃逸出 arena 的生命周期。
pub fn allocate_example<'a>(bump: &'a Bump) -> Vec<i32, &'a Bump> {
    let mut values = Vec::new_in(bump);
    values.push(10);

    values
}

#[cfg(test)]
mod tests {
    use bumpalo::Bump;

    use super::allocate_example;

    #[test]
    fn allocates_example_vector_in_arena() {
        let bump = Bump::new();
        let mut values = allocate_example(&bump);

        assert_eq!(values, [10]);
        assert!(std::ptr::eq(*values.allocator(), &bump));

        for value in 11..=32 {
            values.push(value);
        }

        assert_eq!(values.len(), 23);
        assert_eq!(values.last(), Some(&32));
    }
}
