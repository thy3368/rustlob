use bumpalo::Bump;

pub struct ArenaProbe;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArenaStats {
    pub allocated_before: usize,
    pub allocated_after: usize,
    pub remaining_before: usize,
    pub remaining_after: usize,
    pub consumed_bytes: Option<usize>,
    pub growth_bytes: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArenaViolation {
    Growth(usize),
    ConsumptionUnavailable,
    Consumed { actual: usize, limit: usize },
    Remaining { actual: usize, minimum: usize },
}

impl ArenaProbe {
    /// 测量连续使用周期。重置必须在测量之外执行。
    pub fn measure<T>(arena: &Bump, run: impl FnOnce() -> T) -> (T, ArenaStats) {
        let allocated_before = arena.allocated_bytes();
        let remaining_before = arena.chunk_capacity();
        let result = run();
        let allocated_after = arena.allocated_bytes();
        let remaining_after = arena.chunk_capacity();
        let consumed_bytes = if allocated_before == allocated_after {
            remaining_before.checked_sub(remaining_after)
        } else {
            None
        };
        (
            result,
            ArenaStats {
                allocated_before,
                allocated_after,
                remaining_before,
                remaining_after,
                consumed_bytes,
                growth_bytes: allocated_after.saturating_sub(allocated_before),
            },
        )
    }
}
impl ArenaStats {
    pub fn check_zero_growth(&self) -> Result<(), ArenaViolation> {
        if self.allocated_after < self.allocated_before {
            return Err(ArenaViolation::ConsumptionUnavailable);
        }
        if self.growth_bytes == 0 {
            Ok(())
        } else {
            Err(ArenaViolation::Growth(self.growth_bytes))
        }
    }
    pub fn check_max_consumed_bytes(&self, limit: usize) -> Result<(), ArenaViolation> {
        let actual = self
            .consumed_bytes
            .ok_or(ArenaViolation::ConsumptionUnavailable)?;
        if actual <= limit {
            Ok(())
        } else {
            Err(ArenaViolation::Consumed { actual, limit })
        }
    }
    pub fn check_min_remaining_bytes(&self, minimum: usize) -> Result<(), ArenaViolation> {
        let actual = self.remaining_after;
        if actual >= minimum {
            Ok(())
        } else {
            Err(ArenaViolation::Remaining { actual, minimum })
        }
    }
}
