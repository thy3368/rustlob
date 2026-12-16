pub use super::counter::CounterViolation as WorkViolation;
use super::counter::{Counters, check};
thread_local! { static COUNTERS: Counters<7> = const { Counters::new() }; }

pub struct WorkProbe;
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct WorkStats {
    pub iterations: u64,
    pub comparisons: u64,
    pub nodes_visited: u64,
    pub levels_visited: u64,
    pub records_scanned: u64,
    pub fields_processed: u64,
    pub events_processed: u64,
}
impl WorkProbe {
    pub fn measure<T>(run: impl FnOnce() -> T) -> (T, WorkStats) {
        let (result, values) = COUNTERS.with(|c| c.measure(run));
        (
            result,
            WorkStats {
                iterations: values[0],
                comparisons: values[1],
                nodes_visited: values[2],
                levels_visited: values[3],
                records_scanned: values[4],
                fields_processed: values[5],
                events_processed: values[6],
            },
        )
    }
    pub fn reset() -> Result<(), super::ActiveMeasurement> {
        COUNTERS.with(Counters::reset)
    }
    #[inline]
    pub fn record_iteration() {
        Self::add_iterations(1);
    }
    #[inline]
    pub fn add_iterations(count: u64) {
        COUNTERS.with(|c| c.record(0, count));
    }
    #[inline]
    pub fn record_comparison() {
        Self::add_comparisons(1);
    }
    #[inline]
    pub fn add_comparisons(count: u64) {
        COUNTERS.with(|c| c.record(1, count));
    }
    #[inline]
    pub fn record_node_visit() {
        Self::add_nodes_visited(1);
    }
    #[inline]
    pub fn add_nodes_visited(count: u64) {
        COUNTERS.with(|c| c.record(2, count));
    }
    #[inline]
    pub fn record_level_visit() {
        Self::add_levels_visited(1);
    }
    #[inline]
    pub fn add_levels_visited(count: u64) {
        COUNTERS.with(|c| c.record(3, count));
    }
    #[inline]
    pub fn record_record_scan() {
        Self::add_records_scanned(1);
    }
    #[inline]
    pub fn add_records_scanned(count: u64) {
        COUNTERS.with(|c| c.record(4, count));
    }
    #[inline]
    pub fn record_field() {
        Self::add_fields_processed(1);
    }
    #[inline]
    pub fn add_fields_processed(count: u64) {
        COUNTERS.with(|c| c.record(5, count));
    }
    #[inline]
    pub fn record_event() {
        Self::add_events_processed(1);
    }
    #[inline]
    pub fn add_events_processed(count: u64) {
        COUNTERS.with(|c| c.record(6, count));
    }
}
impl WorkStats {
    pub fn check_max_iterations(&self, limit: u64) -> Result<(), WorkViolation> {
        check("iterations", self.iterations, limit)
    }
    pub fn check_max_comparisons(&self, limit: u64) -> Result<(), WorkViolation> {
        check("comparisons", self.comparisons, limit)
    }
    pub fn check_max_nodes_visited(&self, limit: u64) -> Result<(), WorkViolation> {
        check("nodes_visited", self.nodes_visited, limit)
    }
    pub fn check_max_levels_visited(&self, limit: u64) -> Result<(), WorkViolation> {
        check("levels_visited", self.levels_visited, limit)
    }
    pub fn check_max_records_scanned(&self, limit: u64) -> Result<(), WorkViolation> {
        check("records_scanned", self.records_scanned, limit)
    }
    pub fn check_max_fields_processed(&self, limit: u64) -> Result<(), WorkViolation> {
        check("fields_processed", self.fields_processed, limit)
    }
    pub fn check_max_events_processed(&self, limit: u64) -> Result<(), WorkViolation> {
        check("events_processed", self.events_processed, limit)
    }

    pub fn check_budget(&self, budget: &WorkBudget) -> Result<(), WorkViolation> {
        if let Some(limit) = budget.iterations {
            self.check_max_iterations(limit)?;
        }
        if let Some(limit) = budget.comparisons {
            self.check_max_comparisons(limit)?;
        }
        if let Some(limit) = budget.nodes_visited {
            self.check_max_nodes_visited(limit)?;
        }
        if let Some(limit) = budget.levels_visited {
            self.check_max_levels_visited(limit)?;
        }
        if let Some(limit) = budget.records_scanned {
            self.check_max_records_scanned(limit)?;
        }
        if let Some(limit) = budget.fields_processed {
            self.check_max_fields_processed(limit)?;
        }
        if let Some(limit) = budget.events_processed {
            self.check_max_events_processed(limit)?;
        }
        Ok(())
    }
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct WorkBudget {
    pub iterations: Option<u64>,
    pub comparisons: Option<u64>,
    pub nodes_visited: Option<u64>,
    pub levels_visited: Option<u64>,
    pub records_scanned: Option<u64>,
    pub fields_processed: Option<u64>,
    pub events_processed: Option<u64>,
}
