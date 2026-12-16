#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HardwareStats {
    pub cpu_cycles: Option<u64>,
    pub instructions: Option<u64>,
    pub cache_references: Option<u64>,
    pub cache_misses: Option<u64>,
    pub branch_instructions: Option<u64>,
    pub branch_misses: Option<u64>,
    pub l1_data_misses: Option<u64>,
    pub llc_misses: Option<u64>,
    pub dtlb_misses: Option<u64>,
    pub time_enabled: u64,
    pub time_running: u64,
}
#[derive(Debug, thiserror::Error)]
pub enum HardwareError {
    #[error("unsupported")]
    Unsupported,
    #[error("permission_denied")]
    PermissionDenied,
    #[error("counter_unavailable")]
    CounterUnavailable,
    #[error("invalid perf event group reading")]
    InvalidReading,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}
#[allow(clippy::cast_precision_loss)] // 原始计数保留整数精度，此处仅计算派生比值。
fn ratio(a: Option<u64>, b: Option<u64>) -> Option<f64> {
    let (a, b) = (a?, b?);
    (b != 0).then(|| a as f64 / b as f64)
}
impl HardwareStats {
    pub fn ipc(&self) -> Option<f64> {
        ratio(self.instructions, self.cpu_cycles)
    }
    pub fn cpi(&self) -> Option<f64> {
        ratio(self.cpu_cycles, self.instructions)
    }
    pub fn cache_miss_rate(&self) -> Option<f64> {
        ratio(self.cache_misses, self.cache_references)
    }
    pub fn branch_miss_rate(&self) -> Option<f64> {
        ratio(self.branch_misses, self.branch_instructions)
    }
    pub fn cycles_per_operation(&self, operations: u64) -> Option<f64> {
        ratio(self.cpu_cycles, Some(operations))
    }
    pub fn instructions_per_operation(&self, operations: u64) -> Option<f64> {
        ratio(self.instructions, Some(operations))
    }
    pub fn multiplexed(&self) -> bool {
        self.time_running < self.time_enabled
    }
}

#[cfg(all(
    feature = "hardware-profile",
    target_os = "linux",
    any(target_arch = "aarch64", target_arch = "x86_64")
))]
mod linux;
#[cfg(all(
    feature = "hardware-profile",
    target_os = "linux",
    any(target_arch = "aarch64", target_arch = "x86_64")
))]
pub use linux::HardwareProbe;
#[cfg(all(
    feature = "hardware-profile",
    target_os = "linux",
    any(target_arch = "aarch64", target_arch = "x86_64")
))]
pub(crate) use linux::MigrationCounter;

#[cfg(not(all(
    feature = "hardware-profile",
    target_os = "linux",
    any(target_arch = "aarch64", target_arch = "x86_64")
)))]
mod unsupported;
#[cfg(not(all(
    feature = "hardware-profile",
    target_os = "linux",
    any(target_arch = "aarch64", target_arch = "x86_64")
)))]
pub use unsupported::HardwareProbe;
