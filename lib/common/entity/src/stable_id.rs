use std::fmt::{self, Write};

const FNV_OFFSET_BASIS: u64 = 0xcbf29ce484222325;
const FNV_PRIME: u64 = 0x100000001b3;

/// Stable FNV-1a identity for string business keys used by replay events.
pub fn stable_string_entity_id(value: &str) -> u64 {
    value.bytes().fold(FNV_OFFSET_BASIS, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME)
    })
}

/// 对格式化业务键直接计算稳定 ID，避免先构造临时 `String`。
pub fn stable_formatted_entity_id(arguments: fmt::Arguments<'_>) -> u64 {
    let mut writer = StableIdWriter(FNV_OFFSET_BASIS);
    let _ = writer.write_fmt(arguments);
    writer.0
}

struct StableIdWriter(u64);

impl Write for StableIdWriter {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        self.0 = value.bytes().fold(self.0, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME)
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{stable_formatted_entity_id, stable_string_entity_id};

    #[test]
    fn string_ids_are_stable() {
        assert_eq!(stable_string_entity_id(""), 0xcbf29ce484222325);
        assert_eq!(stable_string_entity_id("a"), 0xaf63dc4c8601ec8c);
        assert_eq!(
            stable_string_entity_id("account-1"),
            stable_string_entity_id("account-1")
        );
        assert_ne!(
            stable_string_entity_id("account-1"),
            stable_string_entity_id("account-2")
        );
    }

    #[test]
    fn formatted_ids_match_materialized_business_keys() {
        assert_eq!(
            stable_formatted_entity_id(format_args!("{}:{}", 42_u64, 7_u64)),
            stable_string_entity_id("42:7")
        );
    }
}
