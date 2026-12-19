//! 测试信封和队列观测。生产消息无需携带时间戳。
use std::time::Instant;

use common_entity::harness::latency_guard::{LatencyError, LatencyStats};

pub struct QueueEnvelope<T> {
    pub message: T,
    pub scheduled: Instant,
    pub enqueued: Instant,
}
#[derive(Debug, Clone, Copy)]
pub struct QueueStats {
    pub enqueued: u64,
    pub dequeued: u64,
    pub rejected: u64,
    pub full_count: u64,
    pub empty_poll_count: u64,
    pub max_depth: usize,
    pub late_count: u64,
    pub dropped_samples: u64,
    pub send_latency: Option<LatencyStats>,
    pub queue_latency: Option<LatencyStats>,
    pub processing_latency: Option<LatencyStats>,
    pub publish_latency: Option<LatencyStats>,
    pub end_to_end_latency: Option<LatencyStats>,
}
#[derive(Debug, PartialEq, Eq)]
pub enum QueueError {
    TimestampOrder,
    Allocation,
    Latency(LatencyError),
}
pub struct QueueProbe {
    enqueued: u64,
    dequeued: u64,
    rejected: u64,
    full: u64,
    empty: u64,
    late: u64,
    dropped: u64,
    max_depth: usize,
    limit: usize,
    samples: [Vec<u64>; 5],
}
impl QueueProbe {
    pub fn new(limit: usize) -> Result<Self, QueueError> {
        let mut samples = std::array::from_fn(|_| Vec::new());
        for series in &mut samples {
            series
                .try_reserve_exact(limit)
                .map_err(|_| QueueError::Allocation)?;
        }
        Ok(Self {
            enqueued: 0,
            dequeued: 0,
            rejected: 0,
            full: 0,
            empty: 0,
            late: 0,
            dropped: 0,
            max_depth: 0,
            limit,
            samples,
        })
    }
    pub fn enqueued<T>(&mut self, envelope: &QueueEnvelope<T>, depth: usize) {
        self.enqueued = self.enqueued.saturating_add(1);
        self.max_depth = self.max_depth.max(depth);
        if envelope.enqueued > envelope.scheduled {
            self.late = self.late.saturating_add(1);
        }
    }
    pub fn rejected(&mut self, full: bool) {
        self.rejected = self.rejected.saturating_add(1);
        if full {
            self.full = self.full.saturating_add(1);
        }
    }
    pub fn empty_poll(&mut self) {
        self.empty = self.empty.saturating_add(1);
    }
    pub fn dequeued(&mut self) {
        self.dequeued = self.dequeued.saturating_add(1);
    }
    pub fn published<T>(
        &mut self,
        envelope: &QueueEnvelope<T>,
        dequeued: Instant,
        processed: Instant,
        published: Instant,
    ) -> Result<(), QueueError> {
        let durations = [
            envelope.enqueued.checked_duration_since(envelope.scheduled),
            dequeued.checked_duration_since(envelope.enqueued),
            processed.checked_duration_since(dequeued),
            published.checked_duration_since(processed),
            published.checked_duration_since(envelope.scheduled),
        ];
        let [
            Some(send),
            Some(queue),
            Some(process),
            Some(publish),
            Some(total),
        ] = durations
        else {
            return Err(QueueError::TimestampOrder);
        };
        if self.samples[0].len() == self.limit {
            self.dropped = self.dropped.saturating_add(1);
            return Ok(());
        }
        for (series, duration) in self
            .samples
            .iter_mut()
            .zip([send, queue, process, publish, total])
        {
            series.push(duration.as_nanos().min(u128::from(u64::MAX)) as u64);
        }
        Ok(())
    }
    pub fn finish(mut self) -> Result<QueueStats, QueueError> {
        fn stats(values: &mut [u64]) -> Result<Option<LatencyStats>, QueueError> {
            if values.is_empty() {
                return Ok(None);
            }
            LatencyStats::from_samples(values, 1)
                .map(Some)
                .map_err(QueueError::Latency)
        }
        let [send, queue, process, publish, total] = &mut self.samples;
        Ok(QueueStats {
            enqueued: self.enqueued,
            dequeued: self.dequeued,
            rejected: self.rejected,
            full_count: self.full,
            empty_poll_count: self.empty,
            max_depth: self.max_depth,
            late_count: self.late,
            dropped_samples: self.dropped,
            send_latency: stats(send)?,
            queue_latency: stats(queue)?,
            processing_latency: stats(process)?,
            publish_latency: stats(publish)?,
            end_to_end_latency: stats(total)?,
        })
    }
}
