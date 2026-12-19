#![allow(clippy::disallowed_methods, reason = "自动 nonce 必须读取当前毫秒时间")]

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub trait NonceProvider: Send + Sync {
    fn next_nonce(&self) -> u64;
}

#[derive(Clone, Default)]
pub struct SharedNonce(Arc<AtomicU64>);

impl NonceProvider for SharedNonce {
    fn next_nonce(&self) -> u64 {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let mut seen = self.0.load(Ordering::Relaxed);
        loop {
            let next = now.max(seen.saturating_add(1));
            match self
                .0
                .compare_exchange_weak(seen, next, Ordering::SeqCst, Ordering::Relaxed)
            {
                Ok(_) => return next,
                Err(actual) => seen = actual,
            }
        }
    }
}
