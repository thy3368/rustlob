use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LatencyConfig {
    pub warmup: usize,
    pub samples: usize,
    pub batch_size: usize,
    pub rounds: usize,
}
impl Default for LatencyConfig {
    fn default() -> Self {
        Self {
            warmup: 10_000,
            samples: 100_000,
            batch_size: 1,
            rounds: 5,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LatencyStats {
    pub samples: u64,
    pub operations: u64,
    pub min_ns: u64,
    pub mean_ns: u64,
    pub p50_ns: u64,
    pub p90_ns: u64,
    pub p99_ns: u64,
    pub p999_ns: u64,
    pub p9999_ns: Option<u64>,
    pub max_ns: u64,
    pub total_ns: u128,
    pub operations_per_second: u64,
    /// 分位数保存原始批次时间。除以此值可保留亚纳秒均摊精度。
    pub batch_size: u64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LatencyError {
    InvalidConfig,
    SampleAllocation,
}
#[derive(Debug)]
pub struct LatencyFailure<E> {
    pub error: E,
    pub round: usize,
    pub completed_samples: usize,
    pub completed_operations: u64,
}
#[derive(Debug)]
pub struct LatencyReport {
    pub rounds: Vec<LatencyStats>,
    pub cold_ns: u64,
    pub timer_cost_ns: u64,
}

pub struct LatencyProbe {
    config: LatencyConfig,
    samples: Vec<u64>,
    rounds: Vec<LatencyStats>,
}

fn nanos(start: Instant) -> u64 {
    start.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64
}
#[allow(clippy::arithmetic_side_effects)] // 两个至多 64 位的因子用 u128 相乘。
fn rank(len: usize, numerator: u128, denominator: u128) -> usize {
    ((len as u128 * numerator).div_ceil(denominator) as usize).saturating_sub(1)
}

impl LatencyStats {
    pub fn from_samples(values: &mut [u64], batch_size: u64) -> Result<Self, LatencyError> {
        let samples = values.len() as u64;
        let operations = samples
            .checked_mul(batch_size)
            .ok_or(LatencyError::InvalidConfig)?;
        if batch_size == 0 || samples == 0 {
            return Err(LatencyError::InvalidConfig);
        }
        values.sort_unstable();
        let total_ns: u128 = values.iter().map(|&x| u128::from(x)).sum();
        let q = |num, den| {
            values
                .get(rank(values.len(), num, den))
                .copied()
                .unwrap_or_default()
        };
        Ok(Self {
            samples,
            operations,
            batch_size,
            total_ns,
            min_ns: values.first().copied().ok_or(LatencyError::InvalidConfig)?,
            mean_ns: total_ns
                .checked_div(u128::from(samples))
                .ok_or(LatencyError::InvalidConfig)? as u64,
            p50_ns: q(1, 2),
            p90_ns: q(9, 10),
            p99_ns: q(99, 100),
            p999_ns: q(999, 1000),
            p9999_ns: (samples >= 10_000).then(|| q(9999, 10000)),
            max_ns: values.last().copied().ok_or(LatencyError::InvalidConfig)?,
            operations_per_second: (u128::from(operations) * 1_000_000_000)
                .checked_div(total_ns)
                .unwrap_or(0)
                .min(u128::from(u64::MAX)) as u64,
        })
    }
    pub fn tail_samples(&self, numerator: u64, denominator: u64) -> Option<u64> {
        if self.samples == 0 || denominator == 0 || numerator == 0 || numerator > denominator {
            return None;
        }
        self.samples
            .checked_sub(rank(self.samples as usize, numerator.into(), denominator.into()) as u64)
    }
}
impl LatencyReport {
    pub fn median_u64(&self, metric: impl Fn(&LatencyStats) -> u64) -> Option<u64> {
        let mut values: Vec<_> = self.rounds.iter().map(metric).collect();
        values.sort_unstable();
        values.get(rank(values.len(), 1, 2)).copied()
    }
}
impl LatencyProbe {
    #[allow(clippy::disallowed_methods)] // 缓冲区在开始计时前预分配。
    pub fn new(config: LatencyConfig) -> Result<Self, LatencyError> {
        if config.rounds == 0
            || config.samples == 0
            || config.batch_size == 0
            || config.samples.checked_mul(config.batch_size).is_none()
        {
            return Err(LatencyError::InvalidConfig);
        }
        let mut samples = Vec::new();
        samples
            .try_reserve_exact(config.samples)
            .map_err(|_| LatencyError::SampleAllocation)?;
        let mut rounds = Vec::new();
        rounds
            .try_reserve_exact(config.rounds)
            .map_err(|_| LatencyError::SampleAllocation)?;
        Ok(Self {
            config,
            samples,
            rounds,
        })
    }

    pub fn run<T, E>(
        &mut self,
        mut operation: impl FnMut() -> Result<T, E>,
    ) -> Result<LatencyReport, LatencyFailure<E>> {
        self.rounds.clear();
        let timer_cost_ns = (0..64).map(|_| nanos(Instant::now())).min().unwrap_or(0);
        let failure = |error, round, completed_samples, completed_operations| LatencyFailure {
            error,
            round,
            completed_samples,
            completed_operations,
        };
        let start = Instant::now();
        std::hint::black_box(operation().map_err(|error| failure(error, 0, 0, 0))?);
        let cold_ns = nanos(start);
        for round in 0..self.config.rounds {
            for _ in 0..self.config.warmup {
                std::hint::black_box(operation().map_err(|error| failure(error, round, 0, 0))?);
            }
            self.samples.clear();
            let mut completed = 0u64;
            for _ in 0..self.config.samples {
                let start = Instant::now();
                for _ in 0..self.config.batch_size {
                    std::hint::black_box(
                        operation().map_err(|error| {
                            failure(error, round, self.samples.len(), completed)
                        })?,
                    );
                    completed = completed.saturating_add(1);
                }
                self.samples.push(nanos(start));
            }
            if let Ok(stats) =
                LatencyStats::from_samples(&mut self.samples, self.config.batch_size as u64)
            {
                self.rounds.push(stats);
            }
        }
        Ok(LatencyReport {
            rounds: self.rounds.clone(),
            cold_ns,
            timer_cost_ns,
        })
    }
}
