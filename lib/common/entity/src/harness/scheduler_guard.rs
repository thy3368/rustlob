#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchedulerScope {
    Process,
    Thread,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchedulerStats {
    pub scope: SchedulerScope,
    pub context_switches: u64,
    pub voluntary_switches: Option<u64>,
    pub involuntary_switches: Option<u64>,
    pub cpu_migrations: Option<u64>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchedulerViolation {
    Switches { actual: u64, limit: u64 },
    Migrations(u64),
    MigrationsUnavailable,
}
#[derive(Debug, thiserror::Error)]
pub enum SchedulerError {
    #[error("unsupported")]
    Unsupported,
    #[error("scheduler counter decreased or overflowed")]
    InvalidReading,
    #[error(transparent)]
    Kernel(#[from] super::kernel_guard::KernelError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}
impl SchedulerStats {
    pub fn check_zero_context_switches(&self) -> Result<(), SchedulerViolation> {
        self.check_max_context_switches(0)
    }
    pub fn check_max_context_switches(&self, limit: u64) -> Result<(), SchedulerViolation> {
        if self.context_switches <= limit {
            Ok(())
        } else {
            Err(SchedulerViolation::Switches {
                actual: self.context_switches,
                limit,
            })
        }
    }
    pub fn check_zero_cpu_migrations(&self) -> Result<(), SchedulerViolation> {
        match self.cpu_migrations {
            Some(0) => Ok(()),
            Some(n) => Err(SchedulerViolation::Migrations(n)),
            None => Err(SchedulerViolation::MigrationsUnavailable),
        }
    }
}
pub struct SchedulerProbe;
impl SchedulerProbe {
    #[cfg(target_os = "macos")]
    pub fn measure<T>(run: impl FnOnce() -> T) -> Result<(T, SchedulerStats), SchedulerError> {
        let before = super::kernel_guard::snapshot()?;
        let result = run();
        let delta = super::kernel_guard::snapshot()?.delta(before);
        Ok((
            result,
            SchedulerStats {
                scope: SchedulerScope::Process,
                context_switches: delta.context_switches.into(),
                voluntary_switches: None,
                involuntary_switches: None,
                cpu_migrations: None,
            },
        ))
    }
    #[cfg(target_os = "linux")]
    pub fn measure<T>(run: impl FnOnce() -> T) -> Result<(T, SchedulerStats), SchedulerError> {
        fn sample() -> Result<(u64, u64), SchedulerError> {
            let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
            // SAFETY: getrusage initializes the supplied writable struct on success.
            if unsafe { libc::getrusage(libc::RUSAGE_THREAD, usage.as_mut_ptr()) } != 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            // SAFETY: getrusage succeeded.
            let usage = unsafe { usage.assume_init() };
            Ok((usage.ru_nvcsw as u64, usage.ru_nivcsw as u64))
        }
        #[cfg(all(
            feature = "hardware-profile",
            any(target_arch = "x86_64", target_arch = "aarch64")
        ))]
        let mut migration = super::hardware_guard::MigrationCounter::open()
            .ok()
            .and_then(|mut probe| probe.read().ok().map(|before| (probe, before)));
        let (v0, i0) = sample()?;
        let result = run();
        let (v1, i1) = sample()?;
        #[cfg(all(
            feature = "hardware-profile",
            any(target_arch = "x86_64", target_arch = "aarch64")
        ))]
        let cpu_migrations = migration
            .as_mut()
            .and_then(|(probe, before)| probe.read().ok()?.checked_sub(*before));
        #[cfg(not(all(
            feature = "hardware-profile",
            any(target_arch = "x86_64", target_arch = "aarch64")
        )))]
        let cpu_migrations = None;
        let voluntary = v1.checked_sub(v0).ok_or(SchedulerError::InvalidReading)?;
        let involuntary = i1.checked_sub(i0).ok_or(SchedulerError::InvalidReading)?;
        Ok((
            result,
            SchedulerStats {
                scope: SchedulerScope::Thread,
                context_switches: voluntary
                    .checked_add(involuntary)
                    .ok_or(SchedulerError::InvalidReading)?,
                voluntary_switches: Some(voluntary),
                involuntary_switches: Some(involuntary),
                cpu_migrations,
            },
        ))
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    pub fn measure<T>(_: impl FnOnce() -> T) -> Result<(T, SchedulerStats), SchedulerError> {
        Err(SchedulerError::Unsupported)
    }
}
