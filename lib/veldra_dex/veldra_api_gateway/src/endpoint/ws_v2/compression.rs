use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use flate2::Compression;
use flate2::write::DeflateEncoder;
use serde_json::Value;

use crate::application::Output;
pub fn compress(data: Value) -> Output {
    let mut stream = DeflateEncoder::new(Vec::with_capacity(512), Compression::fast());
    serde_json::to_writer(&mut stream, &data).map_err(|_| "Invalid event")?;
    Ok(Value::String(STANDARD.encode(
        stream.finish().map_err(|_| "Compression failed")?,
    )))
}
