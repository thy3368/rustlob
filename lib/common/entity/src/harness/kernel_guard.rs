//! macOS 进程级任务事件。计数包含同一进程中的其他线程和探针开销。

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KernelStats {
    pub unix_syscalls: u32,
    pub mach_syscalls: u32,
    pub faults: u32,
    pub pageins: u32,
    pub cow_faults: u32,
    pub messages_sent: u32,
    pub messages_received: u32,
    pub context_switches: u32,
}

impl KernelStats {
    /// Mach 返回 32 位计数器，允许两次采样之间跨过一次回绕。
    pub fn delta(self, before: Self) -> Self {
        Self {
            unix_syscalls: self.unix_syscalls.wrapping_sub(before.unix_syscalls),
            mach_syscalls: self.mach_syscalls.wrapping_sub(before.mach_syscalls),
            faults: self.faults.wrapping_sub(before.faults),
            pageins: self.pageins.wrapping_sub(before.pageins),
            cow_faults: self.cow_faults.wrapping_sub(before.cow_faults),
            messages_sent: self.messages_sent.wrapping_sub(before.messages_sent),
            messages_received: self
                .messages_received
                .wrapping_sub(before.messages_received),
            context_switches: self.context_switches.wrapping_sub(before.context_switches),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum KernelError {
    #[error("内核统计仅支持 macOS")]
    Unsupported,
    #[error("task_info 失败，返回码 {0}")]
    Mach(i32),
    #[error("TASK_EVENTS_INFO 返回长度异常，收到 {0} 个整数")]
    Length(u32),
    #[error("异常探针基线 {0:?}，预期仅一次 Mach 调用")]
    InvalidBaseline(KernelStats),
    #[error("原始计数未包含探针的 Mach 调用")]
    MissingProbeCall,
}

#[cfg(not(target_os = "macos"))]
pub fn snapshot() -> Result<KernelStats, KernelError> {
    Err(KernelError::Unsupported)
}

#[cfg(target_os = "macos")]
pub fn snapshot() -> Result<KernelStats, KernelError> {
    // mach/task_info.h 的 task_events_info 由八个 integer_t 组成。
    const TASK_EVENTS_INFO: u32 = 2;
    unsafe extern "C" {
        static mach_task_self_: u32;
        fn task_info(task: u32, flavor: u32, info: *mut i32, count: *mut u32) -> i32;
    }
    let mut words = [0_i32; 8];
    let mut count = words.len() as u32;
    // SAFETY: 当前任务端口由系统提供，输出缓冲区可写，count 使用整数个数。
    let result = unsafe {
        task_info(
            mach_task_self_,
            TASK_EVENTS_INFO,
            words.as_mut_ptr(),
            &mut count,
        )
    };
    parse_events(result, count, words)
}

#[cfg(any(target_os = "macos", test))]
fn parse_events(result: i32, count: u32, words: [i32; 8]) -> Result<KernelStats, KernelError> {
    if result != 0 {
        return Err(KernelError::Mach(result));
    }
    if count != words.len() as u32 {
        return Err(KernelError::Length(count));
    }
    let [faults, pageins, cow, sent, received, mach, unix, switches] = words;
    Ok(KernelStats {
        unix_syscalls: unix as u32,
        mach_syscalls: mach as u32,
        faults: faults as u32,
        pageins: pageins as u32,
        cow_faults: cow as u32,
        messages_sent: sent as u32,
        messages_received: received as u32,
        context_switches: switches as u32,
    })
}

/// 连续采两次快照，保留空操作的原始增量。
pub fn baseline() -> Result<KernelStats, KernelError> {
    let start = snapshot()?;
    Ok(snapshot()?.delta(start))
}

/// 一个独立 benchmark 在启动时校准，后续每次测量只采两次快照。
#[derive(Debug)]
pub struct KernelProbe {
    baseline: KernelStats,
}

impl KernelProbe {
    pub fn calibrate() -> Result<Self, KernelError> {
        Self::validate(baseline()?)
    }

    fn validate(baseline: KernelStats) -> Result<Self, KernelError> {
        // 两个 task_info 采样点之间仅有一次 Mach 调用。拒绝扣除其他线程的调用。
        if baseline.unix_syscalls != 0 || baseline.mach_syscalls != 1 {
            return Err(KernelError::InvalidBaseline(baseline));
        }
        Ok(Self { baseline })
    }

    /// 首次采样失败时不执行业务。业务失败时直接返回原错误，跳过结束采样。
    pub fn measure<T, E: From<KernelError>>(
        &self,
        operation: impl FnOnce() -> Result<T, E>,
    ) -> Result<(T, KernelMeasurement), E> {
        self.measure_with(snapshot, operation)
    }

    fn measure_with<T, E: From<KernelError>>(
        &self,
        mut sample: impl FnMut() -> Result<KernelStats, KernelError>,
        operation: impl FnOnce() -> Result<T, E>,
    ) -> Result<(T, KernelMeasurement), E> {
        let start = sample()?;
        let value = operation()?;
        let raw = sample()?.delta(start);
        let corrected = KernelStats {
            mach_syscalls: raw
                .mach_syscalls
                .checked_sub(self.baseline.mach_syscalls)
                .ok_or(KernelError::MissingProbeCall)?,
            ..raw
        };
        Ok((
            value,
            KernelMeasurement {
                raw,
                baseline: self.baseline,
                corrected,
            },
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KernelMeasurement {
    pub raw: KernelStats,
    pub baseline: KernelStats,
    pub corrected: KernelStats,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum KernelViolation {
    #[error("热路径发生系统调用 unix={unix} mach={mach}")]
    Syscalls { unix: u32, mach: u32 },
    #[error("热路径发生缺页 faults={faults} pageins={pageins} cow_faults={cow_faults}")]
    PageFaults {
        faults: u32,
        pageins: u32,
        cow_faults: u32,
    },
}

impl KernelMeasurement {
    pub fn check_zero_syscalls(&self) -> Result<(), KernelViolation> {
        let KernelStats {
            unix_syscalls: unix,
            mach_syscalls: mach,
            ..
        } = self.corrected;
        if unix != 0 || mach != 0 {
            return Err(KernelViolation::Syscalls { unix, mach });
        }
        Ok(())
    }

    pub fn check_zero_page_faults(&self) -> Result<(), KernelViolation> {
        let KernelStats {
            faults,
            pageins,
            cow_faults,
            ..
        } = self.corrected;
        if faults != 0 || pageins != 0 || cow_faults != 0 {
            return Err(KernelViolation::PageFaults {
                faults,
                pageins,
                cow_faults,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(n: u32) -> KernelStats {
        KernelStats {
            unix_syscalls: n,
            mach_syscalls: n,
            faults: n,
            pageins: n,
            cow_faults: n,
            messages_sent: n,
            messages_received: n,
            context_switches: n,
        }
    }

    #[test]
    fn all_counters_wrap_independently() {
        assert_eq!(all(7).delta(all(3)), all(4));
        assert_eq!(all(7).delta(all(7)), all(0));
        assert_eq!(all(1).delta(all(u32::MAX)), all(2));
    }

    #[test]
    fn mach_layout_and_errors() {
        assert_eq!(
            parse_events(0, 8, [1, 2, 3, 4, 5, 6, 7, -1]),
            Ok(KernelStats {
                faults: 1,
                pageins: 2,
                cow_faults: 3,
                messages_sent: 4,
                messages_received: 5,
                mach_syscalls: 6,
                unix_syscalls: 7,
                context_switches: u32::MAX,
            })
        );
        for n in [0, 7, 9] {
            assert_eq!(parse_events(0, n, [0; 8]), Err(KernelError::Length(n)));
        }
        assert_eq!(parse_events(5, 0, [0; 8]), Err(KernelError::Mach(5)));
    }

    fn probe() -> KernelProbe {
        KernelProbe {
            baseline: KernelStats {
                mach_syscalls: 1,
                ..all(0)
            },
        }
    }

    #[test]
    fn validates_syscall_cost_only() -> Result<(), KernelError> {
        for (unix_syscalls, mach_syscalls) in [(0, 0), (0, 2), (1, 1)] {
            let base = KernelStats {
                unix_syscalls,
                mach_syscalls,
                ..all(0)
            };
            assert!(
                matches!(KernelProbe::validate(base),Err(KernelError::InvalidBaseline(b)) if b==base)
            );
        }
        let baseline = KernelStats {
            unix_syscalls: 0,
            ..all(1)
        };
        let probe = KernelProbe::validate(baseline)?;
        let mut samples = [all(3), all(5)].into_iter();
        let (value, m) = probe.measure_with(
            || samples.next().ok_or(KernelError::Length(0)),
            || Ok::<_, KernelError>(42),
        )?;
        assert_eq!(value, 42);
        assert_eq!(m.baseline, baseline);
        assert_eq!(m.raw, all(2));
        assert_eq!(
            m.corrected,
            KernelStats {
                mach_syscalls: 1,
                ..all(2)
            }
        );
        assert_eq!(
            probe.measure_with(|| Ok(all(1)), || Ok::<_, KernelError>(())),
            Err(KernelError::MissingProbeCall)
        );
        Ok(())
    }

    #[test]
    fn contracts_report_each_counter() {
        let quiet = KernelStats {
            context_switches: 9,
            messages_sent: 2,
            messages_received: 1,
            ..all(0)
        };
        let measurement = |corrected| KernelMeasurement {
            raw: KernelStats {
                mach_syscalls: 1,
                ..corrected
            },
            baseline: probe().baseline,
            corrected,
        };
        assert_eq!(measurement(quiet).check_zero_syscalls(), Ok(()));
        assert_eq!(measurement(quiet).check_zero_page_faults(), Ok(()));
        for (unix, mach) in [(1, 0), (0, 1)] {
            let m = measurement(KernelStats {
                unix_syscalls: unix,
                mach_syscalls: mach,
                ..quiet
            });
            assert_eq!(
                m.check_zero_syscalls(),
                Err(KernelViolation::Syscalls { unix, mach })
            );
        }
        for (faults, pageins, cow_faults) in [(1, 0, 0), (0, 1, 0), (0, 0, 1)] {
            let m = measurement(KernelStats {
                faults,
                pageins,
                cow_faults,
                ..quiet
            });
            assert_eq!(
                m.check_zero_page_faults(),
                Err(KernelViolation::PageFaults {
                    faults,
                    pageins,
                    cow_faults
                })
            );
        }
    }

    #[test]
    fn propagates_first_error() {
        let mut ran = false;
        let result = probe().measure_with(
            || Err(KernelError::Mach(3)),
            || {
                ran = true;
                Ok::<_, KernelError>(())
            },
        );
        assert_eq!(result, Err(KernelError::Mach(3)));
        assert!(!ran);
        let mut samples = [Ok(all(0)), Err(KernelError::Mach(4))].into_iter();
        let result = probe().measure_with(
            || samples.next().ok_or(KernelError::Length(0))?,
            || Ok::<_, KernelError>(()),
        );
        assert_eq!(result, Err(KernelError::Mach(4)));
        let result = probe().measure_with(
            || Ok(all(0)),
            || Err::<(), Box<dyn std::error::Error>>("业务失败".into()),
        );
        assert_eq!(
            result.err().map(|e| e.to_string()).as_deref(),
            Some("业务失败")
        );
    }

    #[test]
    fn platform_probe() {
        #[cfg(target_os = "macos")]
        assert!(baseline().is_ok());
        #[cfg(not(target_os = "macos"))]
        {
            assert_eq!(snapshot(), Err(KernelError::Unsupported));
            assert_eq!(baseline(), Err(KernelError::Unsupported));
            assert!(matches!(
                KernelProbe::calibrate(),
                Err(KernelError::Unsupported)
            ));
        }
    }
}
