use bumpalo::Bump;

/// 在 arena 中分配示例数据，并返回生命周期绑定到该 arena 的引用。
///
/// `Bump` 销毁时其中分配的对象会统一释放，因此这些引用不能逃逸出 arena
/// 的生命周期。
pub fn allocate_example(bump: &Bump) -> (&mut i32, &mut String) {
    let number = bump.alloc(10);
    let message = bump.alloc(String::from("hello"));

    (number, message)
}

#[cfg(test)]
mod tests {
    use bumpalo::Bump;

    use super::allocate_example;

    #[test]
    fn allocates_example_values_in_arena() {
        let bump = Bump::new();
        let (number, message) = allocate_example(&bump);

        assert_eq!(*number, 10);
        assert_eq!(message, "hello");
    }
}
