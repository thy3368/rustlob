use std::hint::black_box;
use std::time::Instant;

const SAMPLE_COUNT: usize = 101;
const WARMUP_COUNT: usize = 16;
const WORKLOADS: [u64; 3] = [10_000, 100_000, 1_000_000];

#[cfg(target_arch = "x86_64")]
mod platform_clock {
    use std::arch::asm;
    use std::sync::atomic::{Ordering, compiler_fence};

    pub const BACKEND: &str = "Intel LFENCE+RDTSC / RDTSCP+LFENCE";
    pub const UNIT: &str = "TSC ticks";

    #[inline(always)]
    pub fn read_start() -> u64 {
        let low: u32;
        let high: u32;

        compiler_fence(Ordering::SeqCst);
        // SAFETY: LFENCE and RDTSC are unprivileged on x86_64. The outputs fully
        // describe the timestamp and the sequence does not access the stack.
        unsafe {
            asm!(
                "lfence",
                "rdtsc",
                out("eax") low,
                out("edx") high,
                options(nomem, nostack)
            );
        }
        compiler_fence(Ordering::SeqCst);

        (u64::from(high) << 32) | u64::from(low)
    }

    #[inline(always)]
    pub fn read_end() -> u64 {
        let low: u32;
        let high: u32;
        let auxiliary: u32;

        compiler_fence(Ordering::SeqCst);
        // SAFETY: RDTSCP and LFENCE are unprivileged on supported Intel Macs.
        // ECX is the documented auxiliary output and is intentionally ignored.
        unsafe {
            asm!(
                "rdtscp",
                "lfence",
                out("eax") low,
                out("edx") high,
                out("ecx") auxiliary,
                options(nomem, nostack)
            );
        }
        compiler_fence(Ordering::SeqCst);
        let _ = auxiliary;

        (u64::from(high) << 32) | u64::from(low)
    }

    #[inline(always)]
    pub fn elapsed(start: u64, end: u64) -> u64 {
        end.wrapping_sub(start)
    }
}

#[cfg(all(target_arch = "aarch64", target_os = "macos"))]
mod platform_clock {
    use std::sync::OnceLock;

    #[repr(C)]
    struct MachTimebaseInfo {
        numer: u32,
        denom: u32,
    }

    #[derive(Clone, Copy)]
    struct Timebase {
        numer: u32,
        denom: u32,
    }

    unsafe extern "C" {
        fn mach_continuous_time() -> u64;
        fn mach_timebase_info(info: *mut MachTimebaseInfo) -> i32;
    }

    static TIMEBASE: OnceLock<Timebase> = OnceLock::new();

    pub const BACKEND: &str = "Apple Silicon mach_continuous_time";
    pub const UNIT: &str = "ns";

    fn timebase() -> Timebase {
        *TIMEBASE.get_or_init(|| {
            let mut info = MachTimebaseInfo { numer: 0, denom: 0 };
            // SAFETY: `info` points to writable storage with the C layout expected
            // by mach_timebase_info and remains valid for the duration of the call.
            let result = unsafe { mach_timebase_info(&mut info) };
            assert_eq!(result, 0, "mach_timebase_info failed: {result}");
            assert_ne!(
                info.denom, 0,
                "mach_timebase_info returned zero denominator"
            );
            Timebase {
                numer: info.numer,
                denom: info.denom,
            }
        })
    }

    #[inline(always)]
    pub fn read_start() -> u64 {
        // SAFETY: mach_continuous_time takes no arguments and has no preconditions.
        unsafe { mach_continuous_time() }
    }

    #[inline(always)]
    pub fn read_end() -> u64 {
        // SAFETY: mach_continuous_time takes no arguments and has no preconditions.
        unsafe { mach_continuous_time() }
    }

    #[inline(always)]
    pub fn elapsed(start: u64, end: u64) -> u64 {
        let ticks = end.wrapping_sub(start);
        let timebase = timebase();
        let nanoseconds =
            u128::from(ticks) * u128::from(timebase.numer) / u128::from(timebase.denom);
        nanoseconds.min(u128::from(u64::MAX)) as u64
    }
}

#[cfg(not(any(
    target_arch = "x86_64",
    all(target_arch = "aarch64", target_os = "macos")
)))]
compile_error!("this example supports x86_64 and aarch64 macOS only");

#[derive(Clone, Copy)]
struct Sample {
    platform: u64,
    instant_ns: u64,
}

#[derive(Clone, Copy)]
struct Baseline {
    platform: u64,
    instant_ns: u64,
}

fn measure_once<F, T>(work: F) -> Sample
where
    F: FnOnce() -> T,
{
    let instant_start = Instant::now();
    let platform_start = platform_clock::read_start();
    let result = work();
    let platform_end = platform_clock::read_end();
    let instant_ns = instant_start.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64;
    black_box(result);

    Sample {
        platform: platform_clock::elapsed(platform_start, platform_end),
        instant_ns,
    }
}

fn median(values: &mut [u64]) -> u64 {
    values.sort_unstable();
    values[values.len() / 2]
}

fn collect_medians<F, T>(mut work: F) -> Sample
where
    F: FnMut() -> T,
{
    for _ in 0..WARMUP_COUNT {
        black_box(work());
    }

    let mut platform_samples = Vec::with_capacity(SAMPLE_COUNT);
    let mut instant_samples = Vec::with_capacity(SAMPLE_COUNT);
    for _ in 0..SAMPLE_COUNT {
        let sample = measure_once(&mut work);
        platform_samples.push(sample.platform);
        instant_samples.push(sample.instant_ns);
    }

    Sample {
        platform: median(&mut platform_samples),
        instant_ns: median(&mut instant_samples),
    }
}

fn calibrate_baseline() -> Baseline {
    let empty = collect_medians(|| black_box(()));
    Baseline {
        platform: empty.platform,
        instant_ns: empty.instant_ns,
    }
}

#[inline(never)]
fn workload(iterations: u64) -> u64 {
    let mut value = black_box(0x9e37_79b9_7f4a_7c15_u64);
    for index in 0..black_box(iterations) {
        value = black_box(
            value
                .wrapping_mul(0xbf58_476d_1ce4_e5b9)
                .wrapping_add(index.rotate_left(17)),
        );
    }
    black_box(value)
}

fn main() {
    for _ in 0..WARMUP_COUNT {
        black_box(workload(WORKLOADS[WORKLOADS.len() - 1]));
    }
    let baseline = calibrate_baseline();

    println!("backend: {}", platform_clock::BACKEND);
    println!("samples: {SAMPLE_COUNT} (median), warmups: {WARMUP_COUNT}");
    println!(
        "empty measurement median: {} {}, {} ns via Instant",
        baseline.platform,
        platform_clock::UNIT,
        baseline.instant_ns
    );
    println!();
    println!(
        "{:<12} {:>20} {:>20} {:>14}",
        "iterations",
        platform_clock::UNIT,
        "Instant ns",
        "platform/ns"
    );

    for iterations in WORKLOADS {
        let measured = collect_medians(|| workload(iterations));
        let corrected_platform = measured.platform.saturating_sub(baseline.platform);
        let corrected_instant_ns = measured.instant_ns.saturating_sub(baseline.instant_ns);
        let ratio = if corrected_instant_ns == 0 {
            0.0
        } else {
            corrected_platform as f64 / corrected_instant_ns as f64
        };

        println!(
            "{iterations:<12} {corrected_platform:>20} {corrected_instant_ns:>20} {ratio:>14.4}"
        );
    }

    #[cfg(target_arch = "x86_64")]
    println!("\nTSC values are ticks, not nanoseconds; the ratio is observational only.");
}

#[cfg(test)]
mod tests {
    use super::median;

    #[test]
    fn median_selects_middle_value_for_odd_sample_count() {
        let mut values = [9, 1, 5, 3, 7];
        assert_eq!(median(&mut values), 5);
    }
}
