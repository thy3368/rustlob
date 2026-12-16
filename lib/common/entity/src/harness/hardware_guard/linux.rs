use std::fs::File;
use std::io::{self, Read};
use std::marker::PhantomData;
use std::os::fd::{AsRawFd, FromRawFd};
use std::rc::Rc;

use super::{HardwareError, HardwareStats};

const EVENT_COUNT: usize = 9;
const GROUP_FORMAT: u64 = 1 | 2 | 8;
// PERF_TYPE_HARDWARE and PERF_TYPE_HW_CACHE. Read misses for L1D, LLC and DTLB.
const EVENTS: [(u32, u64); EVENT_COUNT] = [
    (0, 0),
    (0, 1),
    (0, 2),
    (0, 3),
    (0, 4),
    (0, 5),
    (3, 1 << 16),
    (3, 2 | (1 << 16)),
    (3, 3 | (1 << 16)),
];

#[repr(C)]
struct EventAttr {
    kind: u32,
    size: u32,
    config: u64,
    sample_period: u64,
    sample_type: u64,
    read_format: u64,
    flags: u64,
    wakeup_events: u32,
    breakpoint_type: u32,
    config1: u64,
}
const _: () = assert!(std::mem::size_of::<EventAttr>() == 64);

fn open_event(
    kind: u32,
    config: u64,
    group: i32,
    read_format: u64,
    flags: u64,
) -> Result<File, HardwareError> {
    let attr = EventAttr {
        kind,
        size: 64,
        config,
        sample_period: 0,
        sample_type: 0,
        read_format,
        flags,
        wakeup_events: 0,
        breakpoint_type: 0,
        config1: 0,
    };
    // SAFETY: attr matches PERF_ATTR_SIZE_VER0. pid=0 and cpu=-1 select the calling thread.
    let fd = unsafe {
        libc::syscall(
            libc::SYS_perf_event_open,
            &raw const attr,
            0i32,
            -1i32,
            group,
            8u64,
        )
    };
    if fd < 0 {
        let error = io::Error::last_os_error();
        return Err(match error.raw_os_error() {
            Some(libc::EACCES | libc::EPERM) => HardwareError::PermissionDenied,
            Some(libc::ENOENT | libc::ENODEV | libc::EOPNOTSUPP | libc::EINVAL) => {
                HardwareError::CounterUnavailable
            }
            Some(libc::ENOSYS) => HardwareError::Unsupported,
            _ => HardwareError::Io(error),
        });
    }
    // SAFETY: a successful syscall returns a fresh owned descriptor.
    Ok(unsafe { File::from_raw_fd(fd as i32) })
}

pub struct HardwareProbe {
    leader: File,
    members: Vec<(usize, File)>,
    leader_index: usize,
    _thread: PhantomData<Rc<()>>,
}
impl HardwareProbe {
    pub fn open() -> Result<Self, HardwareError> {
        let user_only = (1 << 5) | (1 << 6);
        let mut leader = None;
        let mut members = Vec::with_capacity(EVENT_COUNT - 1);
        for (index, (kind, config)) in EVENTS.into_iter().enumerate() {
            let group = leader
                .as_ref()
                .map_or(-1, |(_, file): &(usize, File)| file.as_raw_fd());
            let flags = user_only | u64::from(group == -1);
            match open_event(kind, config, group, GROUP_FORMAT, flags) {
                Ok(file) if group == -1 => leader = Some((index, file)),
                Ok(file) => members.push((index, file)),
                Err(HardwareError::CounterUnavailable) => {}
                Err(error) => return Err(error),
            }
        }
        let (leader_index, leader) = leader.ok_or(HardwareError::CounterUnavailable)?;
        Ok(Self {
            leader,
            members,
            leader_index,
            _thread: PhantomData,
        })
    }
    fn control(file: &File, command: libc::c_ulong) -> Result<(), HardwareError> {
        // SAFETY: the descriptor is a live perf group leader, and argument 1 selects its group.
        if unsafe { libc::ioctl(file.as_raw_fd(), command as _, 1u64) } < 0 {
            return Err(io::Error::last_os_error().into());
        }
        Ok(())
    }
    fn read_group(&mut self) -> Result<([u64; EVENT_COUNT], u64, u64), HardwareError> {
        const WORDS: usize = 3 + EVENT_COUNT;
        let mut bytes = [0u8; WORDS * 8];
        let read = self.leader.read(&mut bytes)?;
        let count = 1 + self.members.len();
        if read != (3 + count) * 8 {
            return Err(HardwareError::InvalidReading);
        }
        let mut words = bytes.chunks_exact(8).map(|word| {
            let mut array = [0; 8];
            array.copy_from_slice(word);
            u64::from_ne_bytes(array)
        });
        if words.next() != Some(count as u64) {
            return Err(HardwareError::InvalidReading);
        }
        let enabled = words.next().ok_or(HardwareError::InvalidReading)?;
        let running = words.next().ok_or(HardwareError::InvalidReading)?;
        let mut values = [0; EVENT_COUNT];
        for (index, value) in std::iter::once(self.leader_index)
            .chain(self.members.iter().map(|(index, _)| *index))
            .zip(words.take(count))
        {
            values[index] = value;
        }
        Ok((values, enabled, running))
    }
    pub fn measure<T>(
        &mut self,
        run: impl FnOnce() -> T,
    ) -> Result<(T, HardwareStats), HardwareError> {
        const ENABLE: libc::c_ulong = 0x2400;
        const DISABLE: libc::c_ulong = 0x2401;
        struct Enabled<'a>(&'a File, bool);
        impl Drop for Enabled<'_> {
            fn drop(&mut self) {
                if self.1 {
                    let _ = HardwareProbe::control(self.0, DISABLE);
                }
            }
        }
        let (before, enabled_before, running_before) = self.read_group()?;
        Self::control(&self.leader, ENABLE)?;
        let mut scope = Enabled(&self.leader, true);
        let result = run();
        Self::control(&self.leader, DISABLE)?;
        scope.1 = false;
        drop(scope);
        let (after, enabled_after, running_after) = self.read_group()?;
        let enabled = enabled_after
            .checked_sub(enabled_before)
            .ok_or(HardwareError::InvalidReading)?;
        let running = running_after
            .checked_sub(running_before)
            .ok_or(HardwareError::InvalidReading)?;
        if running > enabled {
            return Err(HardwareError::InvalidReading);
        }
        let mut values = [None; EVENT_COUNT];
        for index in
            std::iter::once(self.leader_index).chain(self.members.iter().map(|(index, _)| *index))
        {
            let value = after[index]
                .checked_sub(before[index])
                .ok_or(HardwareError::InvalidReading)?;
            values[index] = scale(value, enabled, running)?;
        }
        let [
            cpu_cycles,
            instructions,
            cache_references,
            cache_misses,
            branch_instructions,
            branch_misses,
            l1_data_misses,
            llc_misses,
            dtlb_misses,
        ] = values;
        Ok((
            result,
            HardwareStats {
                cpu_cycles,
                instructions,
                cache_references,
                cache_misses,
                branch_instructions,
                branch_misses,
                l1_data_misses,
                llc_misses,
                dtlb_misses,
                time_enabled: enabled,
                time_running: running,
            },
        ))
    }
}

fn scale(value: u64, enabled: u64, running: u64) -> Result<Option<u64>, HardwareError> {
    (u128::from(value) * u128::from(enabled))
        .checked_div(u128::from(running))
        .map(|v| u64::try_from(v).map_err(|_| HardwareError::InvalidReading))
        .transpose()
}

pub(crate) struct MigrationCounter(File);
impl MigrationCounter {
    pub(crate) fn open() -> Result<Self, HardwareError> {
        open_event(1, 4, -1, 0, 0).map(Self)
    }
    pub(crate) fn read(&mut self) -> Result<u64, HardwareError> {
        let mut bytes = [0; 8];
        self.0.read_exact(&mut bytes)?;
        Ok(u64::from_ne_bytes(bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::scale;
    #[test]
    fn scaling_never_represents_unscheduled_events_as_zero() {
        assert_eq!(scale(0, 10, 0).unwrap(), None);
        assert_eq!(scale(5, 20, 10).unwrap(), Some(10));
        assert_eq!(scale(0, 10, 10).unwrap(), Some(0));
        assert!(scale(u64::MAX, 2, 1).is_err());
    }
}
