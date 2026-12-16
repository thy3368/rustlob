pub use super::counter::CounterViolation as ContentionViolation;
use super::counter::{Counters, check};
thread_local! { static COUNTERS: Counters<9> = const { Counters::new() }; }

pub struct ContentionProbe;
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ContentionStats {
    pub lock_attempts: u64,
    pub contended_locks: u64,
    pub read_locks: u64,
    pub write_locks: u64,
    pub cas_attempts: u64,
    pub cas_retries: u64,
    pub spin_iterations: u64,
    pub parks: u64,
    pub yields: u64,
}
impl ContentionProbe {
    pub fn measure<T>(run: impl FnOnce() -> T) -> (T, ContentionStats) {
        let (result, values) = COUNTERS.with(|c| c.measure(run));
        (
            result,
            ContentionStats {
                lock_attempts: values[0],
                contended_locks: values[1],
                read_locks: values[2],
                write_locks: values[3],
                cas_attempts: values[4],
                cas_retries: values[5],
                spin_iterations: values[6],
                parks: values[7],
                yields: values[8],
            },
        )
    }
    pub fn reset() -> Result<(), super::ActiveMeasurement> {
        COUNTERS.with(Counters::reset)
    }
    #[inline]
    pub fn record_lock_attempt() {
        Self::add_lock_attempts(1);
    }
    #[inline]
    pub fn add_lock_attempts(count: u64) {
        COUNTERS.with(|c| c.record(0, count));
    }
    #[inline]
    pub fn record_contention() {
        Self::add_contended_locks(1);
    }
    #[inline]
    pub fn add_contended_locks(count: u64) {
        COUNTERS.with(|c| c.record(1, count));
    }
    #[inline]
    pub fn record_read_lock() {
        Self::add_read_locks(1);
    }
    #[inline]
    pub fn add_read_locks(count: u64) {
        COUNTERS.with(|c| c.record(2, count));
    }
    #[inline]
    pub fn record_write_lock() {
        Self::add_write_locks(1);
    }
    #[inline]
    pub fn add_write_locks(count: u64) {
        COUNTERS.with(|c| c.record(3, count));
    }
    #[inline]
    pub fn record_cas_attempt() {
        Self::add_cas_attempts(1);
    }
    #[inline]
    pub fn add_cas_attempts(count: u64) {
        COUNTERS.with(|c| c.record(4, count));
    }
    #[inline]
    pub fn record_cas_retry() {
        Self::add_cas_retries(1);
    }
    #[inline]
    pub fn add_cas_retries(count: u64) {
        COUNTERS.with(|c| c.record(5, count));
    }
    #[inline]
    pub fn record_spin() {
        Self::add_spin_iterations(1);
    }
    #[inline]
    pub fn add_spin_iterations(count: u64) {
        COUNTERS.with(|c| c.record(6, count));
    }
    #[inline]
    pub fn record_park() {
        Self::add_parks(1);
    }
    #[inline]
    pub fn add_parks(count: u64) {
        COUNTERS.with(|c| c.record(7, count));
    }
    #[inline]
    pub fn record_yield() {
        Self::add_yields(1);
    }
    #[inline]
    pub fn add_yields(count: u64) {
        COUNTERS.with(|c| c.record(8, count));
    }
}
impl ContentionStats {
    pub fn check_max_lock_attempts(&self, limit: u64) -> Result<(), ContentionViolation> {
        check("lock_attempts", self.lock_attempts, limit)
    }
    pub fn check_max_contended_locks(&self, limit: u64) -> Result<(), ContentionViolation> {
        check("contended_locks", self.contended_locks, limit)
    }
    pub fn check_max_read_locks(&self, limit: u64) -> Result<(), ContentionViolation> {
        check("read_locks", self.read_locks, limit)
    }
    pub fn check_max_write_locks(&self, limit: u64) -> Result<(), ContentionViolation> {
        check("write_locks", self.write_locks, limit)
    }
    pub fn check_max_cas_attempts(&self, limit: u64) -> Result<(), ContentionViolation> {
        check("cas_attempts", self.cas_attempts, limit)
    }
    pub fn check_max_cas_retries(&self, limit: u64) -> Result<(), ContentionViolation> {
        check("cas_retries", self.cas_retries, limit)
    }
    pub fn check_max_spin_iterations(&self, limit: u64) -> Result<(), ContentionViolation> {
        check("spin_iterations", self.spin_iterations, limit)
    }
    pub fn check_max_parks(&self, limit: u64) -> Result<(), ContentionViolation> {
        check("parks", self.parks, limit)
    }
    pub fn check_max_yields(&self, limit: u64) -> Result<(), ContentionViolation> {
        check("yields", self.yields, limit)
    }
    pub fn check_zero_locks(&self) -> Result<(), ContentionViolation> {
        self.check_max_lock_attempts(0)?;
        self.check_max_read_locks(0)?;
        self.check_max_write_locks(0)
    }
    pub fn check_zero_contention(&self) -> Result<(), ContentionViolation> {
        self.check_max_contended_locks(0)
    }
    pub fn check_zero_blocking(&self) -> Result<(), ContentionViolation> {
        self.check_max_parks(0)?;
        self.check_max_yields(0)
    }
    pub fn check_zero_retries(&self) -> Result<(), ContentionViolation> {
        self.check_max_cas_retries(0)
    }
    pub fn check_max_spins(&self, limit: u64) -> Result<(), ContentionViolation> {
        self.check_max_spin_iterations(limit)
    }
}
