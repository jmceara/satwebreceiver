// SPDX-License-Identifier: GPL-3.0-or-later

//! Operating-system calls of the thread facilities: priority and core affinity of the calling
//! thread. Best effort, never privileged: a refusal is an `Err` with the system's reason.
//!
//! - Linux: per-thread nice value (`setpriority(PRIO_PROCESS, tid, nice)`; on Linux the nice value
//!   belongs to the thread) and `sched_setaffinity(0, …)`. Lowering the priority is always allowed;
//!   raising it needs `CAP_SYS_NICE` or an `RLIMIT_NICE` above the default, so it is usually refused.
//! - Windows: `SetThreadPriority` and `SetThreadAffinityMask` on the current thread; both are allowed
//!   to an unprivileged process within its priority class.
//! - Other systems: nothing is changed and `Unsupported` is reported.
//!
//! The only `unsafe` of the module is here, one call per block (FFI rule of `standards.md`).

use super::PriorityLevel;

/// Seam over the system calls, so that the denial paths can be tested.
pub(crate) trait ThreadOs: Send + Sync {
    /// Applies a priority level to the calling thread.
    fn set_priority(&self, level: PriorityLevel) -> Result<(), String>;
    /// Restricts the calling thread to one logical core.
    fn set_affinity(&self, core: usize) -> Result<(), String>;
}

/// The real system.
pub(crate) struct NativeOs;

impl ThreadOs for NativeOs {
    fn set_priority(&self, level: PriorityLevel) -> Result<(), String> {
        imp::set_priority(level)
    }

    fn set_affinity(&self, core: usize) -> Result<(), String> {
        imp::set_affinity(core)
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::PriorityLevel;

    /// Linux nice value requested for each level (`0` is the default).
    const LINUX_NICE_ELEVATED: i32 = -10;
    /// See [`LINUX_NICE_ELEVATED`].
    const LINUX_NICE_LOWERED: i32 = 10;

    fn last_error() -> String {
        std::io::Error::last_os_error().to_string()
    }

    #[allow(unsafe_code)]
    pub(super) fn set_priority(level: PriorityLevel) -> Result<(), String> {
        let nice = match level {
            PriorityLevel::Normal => 0,
            PriorityLevel::Elevated => LINUX_NICE_ELEVATED,
            PriorityLevel::Lowered => LINUX_NICE_LOWERED,
        };
        // SAFETY: `SYS_gettid` takes no argument and returns the caller's thread identifier.
        let tid = unsafe { libc::syscall(libc::SYS_gettid) };
        let who = libc::id_t::try_from(tid).map_err(|_| "invalid thread identifier".to_owned())?;
        // SAFETY: plain system call on scalar arguments; `who` is the calling thread, whose nice
        // value is the only thing changed.
        let result = unsafe { libc::setpriority(libc::PRIO_PROCESS, who, nice) };
        if result == 0 {
            Ok(())
        } else {
            Err(last_error())
        }
    }

    #[allow(unsafe_code)]
    pub(super) fn set_affinity(core: usize) -> Result<(), String> {
        let bits = 8 * std::mem::size_of::<libc::cpu_set_t>();
        if core >= bits {
            return Err(format!("core {core} is beyond the CPU set ({bits} cores)"));
        }
        // SAFETY: `cpu_set_t` is a plain bit array; all-zero is the empty set.
        let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
        // SAFETY: `core` is below the number of bits of the set (checked above).
        unsafe { libc::CPU_SET(core, &mut set) };
        // SAFETY: pid 0 is the calling thread; `set` is a valid set of the size passed.
        let result = unsafe {
            libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &raw const set)
        };
        if result == 0 {
            Ok(())
        } else {
            Err(last_error())
        }
    }
}

#[cfg(windows)]
mod imp {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadAffinityMask, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
        THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_NORMAL,
    };

    use super::PriorityLevel;

    fn last_error() -> String {
        std::io::Error::last_os_error().to_string()
    }

    #[allow(unsafe_code)]
    pub(super) fn set_priority(level: PriorityLevel) -> Result<(), String> {
        let priority = match level {
            PriorityLevel::Normal => THREAD_PRIORITY_NORMAL,
            PriorityLevel::Elevated => THREAD_PRIORITY_HIGHEST,
            PriorityLevel::Lowered => THREAD_PRIORITY_BELOW_NORMAL,
        };
        // SAFETY: the pseudo-handle of the current thread is always valid; the priority is one of
        // the documented constants.
        let ok = unsafe { SetThreadPriority(GetCurrentThread(), priority) };
        if ok == 0 { Err(last_error()) } else { Ok(()) }
    }

    #[allow(unsafe_code)]
    pub(super) fn set_affinity(core: usize) -> Result<(), String> {
        if core >= usize::BITS as usize {
            return Err(format!(
                "core {core} is beyond the affinity mask ({} cores)",
                usize::BITS
            ));
        }
        // SAFETY: the pseudo-handle of the current thread is always valid; a mask with one bit
        // below the mask width is a valid argument (refused by the system if the core is absent).
        let previous = unsafe { SetThreadAffinityMask(GetCurrentThread(), 1usize << core) };
        if previous == 0 {
            Err(last_error())
        } else {
            Ok(())
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod imp {
    use super::PriorityLevel;

    pub(super) fn set_priority(_level: PriorityLevel) -> Result<(), String> {
        Err("not supported on this operating system".to_owned())
    }

    pub(super) fn set_affinity(_core: usize) -> Result<(), String> {
        Err("not supported on this operating system".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowering_the_priority_of_a_thread_is_allowed_without_privileges() {
        let result = std::thread::spawn(|| NativeOs.set_priority(PriorityLevel::Lowered))
            .join()
            .unwrap_or_else(|_| Err("panicked".to_owned()));
        if cfg!(any(target_os = "linux", windows)) {
            assert_eq!(result, Ok(()));
        } else {
            assert!(result.is_err());
        }
    }

    #[test]
    fn elevation_either_succeeds_or_reports_the_reason() {
        let result = std::thread::spawn(|| NativeOs.set_priority(PriorityLevel::Elevated))
            .join()
            .unwrap_or_else(|_| Err("panicked".to_owned()));
        if let Err(reason) = result {
            assert_ne!(reason, String::new());
        }
    }

    #[test]
    fn affinity_to_core_zero_works_and_an_absurd_core_is_refused() {
        let zero = std::thread::spawn(|| NativeOs.set_affinity(0))
            .join()
            .unwrap_or_else(|_| Err("panicked".to_owned()));
        if cfg!(any(target_os = "linux", windows)) {
            assert_eq!(zero, Ok(()));
        }
        let absurd = std::thread::spawn(|| NativeOs.set_affinity(100_000))
            .join()
            .unwrap_or_else(|_| Err("panicked".to_owned()));
        assert!(absurd.is_err());
    }
}
