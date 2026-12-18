use serde_json::Value;

use crate::endpoint::{INVALID, address};
pub struct Request<'a> {
    pub action: &'a Value,
    pub signature: &'a Value,
    pub nonce: u64,
    pub expires: Option<u64>,
    pub vault: Option<&'a str>,
}
pub fn parse(v: &Value) -> Result<Request<'_>, &'static str> {
    let vault = match &v["vaultAddress"] {
        Value::Null => None,
        Value::String(s) if address(s) => Some(s.as_str()),
        _ => return Err(INVALID),
    };
    let expires = match &v["expiresAfter"] {
        Value::Null => None,
        x => Some(x.as_u64().ok_or(INVALID)?),
    };
    if !v["signature"].is_object() {
        return Err(INVALID);
    }
    Ok(Request {
        action: &v["action"],
        signature: &v["signature"],
        nonce: v["nonce"].as_u64().ok_or(INVALID)?,
        vault,
        expires,
    })
}
