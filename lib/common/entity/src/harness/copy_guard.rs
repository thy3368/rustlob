pub use super::counter::CounterViolation as CopyViolation;
use super::counter::{Counters, check};
thread_local! { static COUNTERS: Counters<5> = const { Counters::new() }; }

pub struct CopyProbe;
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CopyStats {
    pub copy_count: u64,
    pub copied_bytes: u64,
    pub clone_count: u64,
    pub serialized_bytes: u64,
    pub deserialized_bytes: u64,
}
impl CopyProbe {
    pub fn measure<T>(run: impl FnOnce() -> T) -> (T, CopyStats) {
        let (result, values) = COUNTERS.with(|c| c.measure(run));
        (
            result,
            CopyStats {
                copy_count: values[0],
                copied_bytes: values[1],
                clone_count: values[2],
                serialized_bytes: values[3],
                deserialized_bytes: values[4],
            },
        )
    }
    pub fn reset() -> Result<(), super::ActiveMeasurement> {
        COUNTERS.with(Counters::reset)
    }
    #[inline]
    pub fn add_copy_count(count: u64) {
        COUNTERS.with(|c| c.record(0, count));
    }
    #[inline]
    pub fn add_copied_bytes(count: u64) {
        COUNTERS.with(|c| c.record(1, count));
    }
    #[inline]
    pub fn record_clone() {
        Self::add_clone_count(1);
    }
    #[inline]
    pub fn add_clone_count(count: u64) {
        COUNTERS.with(|c| c.record(2, count));
    }
    #[inline]
    pub fn add_serialized_bytes(count: u64) {
        COUNTERS.with(|c| c.record(3, count));
    }
    #[inline]
    pub fn add_deserialized_bytes(count: u64) {
        COUNTERS.with(|c| c.record(4, count));
    }
    #[inline]
    pub fn record_copy(bytes: usize) {
        COUNTERS.with(|c| {
            c.record(0, 1);
            c.record(1, bytes as u64);
        });
    }
    #[inline]
    pub fn record_serialized(bytes: usize) {
        Self::add_serialized_bytes(bytes as u64);
    }
    #[inline]
    pub fn record_deserialized(bytes: usize) {
        Self::add_deserialized_bytes(bytes as u64);
    }
}
impl CopyStats {
    pub fn check_max_copy_count(&self, limit: u64) -> Result<(), CopyViolation> {
        check("copy_count", self.copy_count, limit)
    }
    pub fn check_max_copied_bytes(&self, limit: u64) -> Result<(), CopyViolation> {
        check("copied_bytes", self.copied_bytes, limit)
    }
    pub fn check_max_clone_count(&self, limit: u64) -> Result<(), CopyViolation> {
        check("clone_count", self.clone_count, limit)
    }
    pub fn check_max_serialized_bytes(&self, limit: u64) -> Result<(), CopyViolation> {
        check("serialized_bytes", self.serialized_bytes, limit)
    }
    pub fn check_max_deserialized_bytes(&self, limit: u64) -> Result<(), CopyViolation> {
        check("deserialized_bytes", self.deserialized_bytes, limit)
    }
    pub fn check_zero_copy(&self) -> Result<(), CopyViolation> {
        self.check_max_copy_count(0)?;
        self.check_max_copied_bytes(0)?;
        self.check_max_clone_count(0)
    }
}
