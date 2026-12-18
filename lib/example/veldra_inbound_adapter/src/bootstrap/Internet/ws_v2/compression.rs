use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use flate2::{Decompress, FlushDecompress, Status};
use serde::de::DeserializeOwned;

pub const MAX_DECOMPRESSED_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub(crate) enum DecodeError {
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Base64(#[from] base64::DecodeError),
    #[error(transparent)]
    Deflate(#[from] flate2::DecompressError),
    #[error("raw DEFLATE stream is incomplete or has trailing bytes")]
    DeflateBoundary,
    #[error("decompressed payload exceeds {0} bytes")]
    OutputLimit(usize),
    #[error("missing data field")]
    MissingData,
    #[error("invalid {0}")]
    Invalid(&'static str),
}

pub(crate) fn decode<T: DeserializeOwned>(encoded: &str) -> Result<T, DecodeError> {
    let input = STANDARD.decode(encoded)?;
    let output = inflate(&input, MAX_DECOMPRESSED_BYTES)?;
    Ok(serde_json::from_slice(&output)?)
}

pub(crate) fn inflate(input: &[u8], limit: usize) -> Result<Vec<u8>, DecodeError> {
    let mut stream = Decompress::new(false);
    let mut output = Vec::new();
    let mut chunk = [0; 8192];
    let mut remaining = input;
    loop {
        let in_before = stream.total_in();
        let out_before = stream.total_out();
        let status = stream.decompress(remaining, &mut chunk, FlushDecompress::None)?;
        let read = stream.total_in().saturating_sub(in_before) as usize;
        let written = stream.total_out().saturating_sub(out_before) as usize;
        if written > limit.saturating_sub(output.len()) {
            return Err(DecodeError::OutputLimit(limit));
        }
        output.extend_from_slice(chunk.get(..written).ok_or(DecodeError::DeflateBoundary)?);
        remaining = remaining.get(read..).ok_or(DecodeError::DeflateBoundary)?;
        if status == Status::StreamEnd {
            return if remaining.is_empty() {
                Ok(output)
            } else {
                Err(DecodeError::DeflateBoundary)
            };
        }
        if read == 0 && written == 0 {
            return Err(DecodeError::DeflateBoundary);
        }
    }
}
