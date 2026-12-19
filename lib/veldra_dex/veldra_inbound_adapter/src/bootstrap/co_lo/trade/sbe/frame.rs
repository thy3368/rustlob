use thiserror::Error;

use super::MAX_FRAME_LEN;

const LENGTH_LEN: usize = 4;
const REQUEST_ID_LEN: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub request_id: u64,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum FrameError {
    #[error("frame length {0} is smaller than the request id")]
    TooShort(usize),
    #[error("frame length {0} exceeds the 1 MiB limit")]
    TooLarge(usize),
}

#[derive(Debug, Default)]
pub struct FrameDecoder {
    buffered: Vec<u8>,
}

impl FrameDecoder {
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<Frame>, FrameError> {
        self.buffered.extend_from_slice(bytes);
        let mut frames = Vec::with_capacity(1);
        let mut consumed = 0_usize;

        while let Some(length_end) = consumed.checked_add(LENGTH_LEN) {
            let Some(length_bytes) = self.buffered.get(consumed..length_end) else {
                break;
            };
            let frame_len = usize::try_from(u32::from_le_bytes(
                length_bytes
                    .try_into()
                    .map_err(|_| FrameError::TooShort(0))?,
            ))
            .map_err(|_| FrameError::TooLarge(usize::MAX))?;
            validate_frame_len(frame_len)?;
            let total_len = LENGTH_LEN
                .checked_add(frame_len)
                .ok_or(FrameError::TooLarge(frame_len))?;
            let frame_end = consumed
                .checked_add(total_len)
                .ok_or(FrameError::TooLarge(frame_len))?;
            let Some(frame_bytes) = self.buffered.get(length_end..frame_end) else {
                break;
            };
            let request_id = u64::from_le_bytes(
                frame_bytes
                    .get(..REQUEST_ID_LEN)
                    .ok_or(FrameError::TooShort(frame_len))?
                    .try_into()
                    .map_err(|_| FrameError::TooShort(frame_len))?,
            );
            frames.push(Frame {
                request_id,
                payload: frame_bytes
                    .get(REQUEST_ID_LEN..)
                    .ok_or(FrameError::TooShort(frame_len))?
                    .to_vec(),
            });
            consumed = frame_end;
        }

        if consumed != 0 {
            self.buffered.drain(..consumed);
        }
        Ok(frames)
    }

    pub fn finish(self) -> Result<(), FrameError> {
        if self.buffered.is_empty() {
            Ok(())
        } else {
            Err(FrameError::TooShort(self.buffered.len()))
        }
    }
}

pub fn encode_frame(request_id: u64, payload: &[u8]) -> Result<Vec<u8>, FrameError> {
    let frame_len = REQUEST_ID_LEN
        .checked_add(payload.len())
        .ok_or(FrameError::TooLarge(payload.len()))?;
    validate_frame_len(frame_len)?;
    let frame_len_u32 = u32::try_from(frame_len).map_err(|_| FrameError::TooLarge(frame_len))?;
    let capacity = LENGTH_LEN
        .checked_add(frame_len)
        .ok_or(FrameError::TooLarge(frame_len))?;
    let mut output = Vec::with_capacity(capacity);
    output.extend_from_slice(&frame_len_u32.to_le_bytes());
    output.extend_from_slice(&request_id.to_le_bytes());
    output.extend_from_slice(payload);
    Ok(output)
}

pub fn validate_frame_len(frame_len: usize) -> Result<(), FrameError> {
    if frame_len < REQUEST_ID_LEN {
        return Err(FrameError::TooShort(frame_len));
    }
    if frame_len > MAX_FRAME_LEN {
        return Err(FrameError::TooLarge(frame_len));
    }
    Ok(())
}
