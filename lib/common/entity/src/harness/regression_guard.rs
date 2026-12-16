use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Environment {
    pub cpu: String,
    pub architecture: String,
    pub os: String,
    pub rustc: String,
    pub cargo_profile: String,
    pub features: Vec<String>,
    pub scenario: String,
    pub workload_size: u64,
    pub warmup: u64,
    pub samples: u64,
    pub batch_size: u64,
    pub scope: String,
}
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Metrics {
    pub p50_ns: Option<f64>,
    pub p99_ns: Option<f64>,
    pub p999_ns: Option<f64>,
    pub throughput: Option<f64>,
    pub cycles_per_op: Option<f64>,
    pub instructions_per_op: Option<f64>,
    pub heap_activity: Option<[u64; 3]>,
    pub arena_consumed_bytes: Option<usize>,
    pub work: std::collections::BTreeMap<String, u64>,
    pub copied_bytes: Option<u64>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Baseline {
    pub commit: String,
    pub environment: Environment,
    pub metrics: Metrics,
}
#[derive(Debug, PartialEq)]
pub struct RegressionWarning {
    pub metric: &'static str,
    pub baseline: f64,
    pub current: f64,
    pub threshold_percent: u8,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegressionError {
    MissingBaseline,
    EnvironmentMismatch,
    InvalidMetric(&'static str),
}
pub struct RegressionProbe;
impl RegressionProbe {
    pub fn compare(
        baseline: Option<&Baseline>,
        current: &Baseline,
    ) -> Result<Vec<RegressionWarning>, RegressionError> {
        let baseline = baseline.ok_or(RegressionError::MissingBaseline)?;
        if current.environment != baseline.environment {
            return Err(RegressionError::EnvironmentMismatch);
        }
        let b = &baseline.metrics;
        let c = &current.metrics;
        let mut warnings = Vec::with_capacity(6);
        for (metric, before, after, threshold, decrease) in [
            ("p50_ns", b.p50_ns, c.p50_ns, 5, false),
            ("p99_ns", b.p99_ns, c.p99_ns, 10, false),
            ("p999_ns", b.p999_ns, c.p999_ns, 15, false),
            ("throughput", b.throughput, c.throughput, 5, true),
            ("cycles_per_op", b.cycles_per_op, c.cycles_per_op, 5, false),
            (
                "instructions_per_op",
                b.instructions_per_op,
                c.instructions_per_op,
                5,
                false,
            ),
        ] {
            for value in [before, after].into_iter().flatten() {
                if !value.is_finite() || value < 0.0 {
                    return Err(RegressionError::InvalidMetric(metric));
                }
            }
            if let (Some(before), Some(after)) = (before, after) {
                let boundary = before
                    + (before / 100.0 * f64::from(threshold)) * if decrease { -1.0 } else { 1.0 };
                if if decrease {
                    after < boundary
                } else {
                    after > boundary
                } {
                    warnings.push(RegressionWarning {
                        metric,
                        baseline: before,
                        current: after,
                        threshold_percent: threshold,
                    });
                }
            }
        }
        Ok(warnings)
    }
}
