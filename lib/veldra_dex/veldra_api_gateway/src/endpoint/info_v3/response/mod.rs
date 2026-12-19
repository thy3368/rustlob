use serde_json::Value;
pub fn basic_order(mut row: Value) -> Value {
    if let Some(fields) = row.as_object_mut() {
        fields.retain(|k, _| {
            matches!(
                k.as_str(),
                "coin"
                    | "limitPx"
                    | "oid"
                    | "side"
                    | "sz"
                    | "timestamp"
                    | "origSz"
                    | "cloid"
                    | "reduceOnly"
            )
        })
    }
    row
}
