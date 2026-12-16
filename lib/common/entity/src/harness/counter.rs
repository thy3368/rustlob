use std::cell::Cell;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CounterViolation {
    Exceeded {
        metric: &'static str,
        actual: u64,
        limit: u64,
    },
    Invalid {
        metric: &'static str,
    },
}

pub(super) fn check(metric: &'static str, actual: u64, limit: u64) -> Result<(), CounterViolation> {
    if actual == u64::MAX {
        Err(CounterViolation::Invalid { metric })
    } else if actual > limit {
        Err(CounterViolation::Exceeded {
            metric,
            actual,
            limit,
        })
    } else {
        Ok(())
    }
}

pub(super) struct Counters<const N: usize> {
    active: Cell<bool>,
    values: [Cell<u64>; N],
}
impl<const N: usize> Counters<N> {
    pub const fn new() -> Self {
        Self {
            active: Cell::new(false),
            values: [const { Cell::new(0) }; N],
        }
    }
    #[inline]
    pub fn record(&self, index: usize, count: u64) {
        if !self.active.get() {
            return;
        }
        if let Some(value) = self.values.get(index) {
            value.set(value.get().saturating_add(count));
        }
    }
    pub fn reset(&self) -> Result<(), super::ActiveMeasurement> {
        if self.active.get() {
            return Err(super::ActiveMeasurement);
        }
        self.values.iter().for_each(|value| value.set(0));
        Ok(())
    }
    pub fn measure<T>(&self, run: impl FnOnce() -> T) -> (T, [u64; N]) {
        struct Scope<'a>(&'a Cell<bool>, bool);
        impl Drop for Scope<'_> {
            fn drop(&mut self) {
                self.0.set(self.1);
            }
        }
        let before = self.values.each_ref().map(Cell::get);
        let scope = Scope(&self.active, self.active.replace(true));
        let result = run();
        drop(scope);
        let mut delta = [0; N];
        for ((slot, after), before) in delta.iter_mut().zip(&self.values).zip(before) {
            let after = after.get();
            *slot = if after == u64::MAX {
                u64::MAX
            } else {
                after.checked_sub(before).unwrap_or(u64::MAX)
            };
        }
        (result, delta)
    }
}
