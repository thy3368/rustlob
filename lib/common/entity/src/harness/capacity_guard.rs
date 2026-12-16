use std::collections::{HashMap, VecDeque};
use std::hash::{BuildHasher, Hash};

pub trait CapacitySource {
    fn len_capacity(&self) -> (usize, usize);
}
macro_rules! capacity_source {
    ($ty:ty $(, $gen:tt)*) => {
        impl<$($gen),*> CapacitySource for $ty {
            fn len_capacity(&self) -> (usize, usize) { (self.len(), self.capacity()) }
        }
    }
}
capacity_source!(Vec<T>, T);
capacity_source!(VecDeque<T>, T);
capacity_source!(String);
capacity_source!(bumpalo::collections::Vec<'a, T>, 'a, T);
capacity_source!(bumpalo::collections::String<'a>, 'a);
impl<K: Eq + Hash, V, S: BuildHasher> CapacitySource for HashMap<K, V, S> {
    fn len_capacity(&self) -> (usize, usize) {
        (self.len(), self.capacity())
    }
}
pub struct CapacityProbe;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapacitySnapshot {
    pub len: usize,
    pub capacity: usize,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapacityStats {
    pub len_before: usize,
    pub len_after: usize,
    pub capacity_before: usize,
    pub capacity_after: usize,
    pub growth: usize,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapacityViolation {
    Growth(usize),
    Remaining { actual: usize, minimum: usize },
}

impl CapacityProbe {
    pub fn snapshot(container: &impl CapacitySource) -> CapacitySnapshot {
        let (len, capacity) = container.len_capacity();
        CapacitySnapshot { len, capacity }
    }
}
impl CapacitySnapshot {
    pub fn delta(self, before: Self) -> CapacityStats {
        CapacityStats {
            len_before: before.len,
            len_after: self.len,
            capacity_before: before.capacity,
            capacity_after: self.capacity,
            growth: self.capacity.saturating_sub(before.capacity),
        }
    }
}
impl CapacityStats {
    pub fn check_zero_growth(&self) -> Result<(), CapacityViolation> {
        if self.growth == 0 {
            Ok(())
        } else {
            Err(CapacityViolation::Growth(self.growth))
        }
    }
    pub fn check_min_remaining(&self, minimum: usize) -> Result<(), CapacityViolation> {
        let actual = self.capacity_after.saturating_sub(self.len_after);
        if actual >= minimum {
            Ok(())
        } else {
            Err(CapacityViolation::Remaining { actual, minimum })
        }
    }
}
