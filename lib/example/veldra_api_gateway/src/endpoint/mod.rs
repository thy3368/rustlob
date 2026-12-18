pub mod exchange_v5;
pub mod info_v3;
pub mod ws_v2;
pub(crate) fn address(v: &str) -> bool {
    v.len() == 42 && v.starts_with("0x") && v[2..].bytes().all(|b| b.is_ascii_hexdigit())
}
pub(crate) const INVALID: &str = "Failed to deserialize the JSON body into the target type";
