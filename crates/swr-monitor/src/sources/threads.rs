// SPDX-License-Identifier: GPL-3.0-or-later

//! CPU time per thread role (task 066): the CPU used by the threads of the process, grouped by the
//! role their name gives (`docs/architecture/threading.md`: `swr-acq-*` acquisition, `swr-sig-*`
//! and `swr-dec-*` DSP, `swr-storage` storage, `swr-rec-*`, `swr-fft-*` and `swr-img-*` lowered
//! priority, every other `swr-*` thread service). Read from `/proc/self/task` on Linux; other
//! systems do not give it without privileges or native calls, and the measurements are
//! `unavailable` there.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use crate::source::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Reading, SourceFailure, Value,
};

/// Clock ticks per second of the `/proc` CPU times (`USER_HZ`, 100 on every Linux architecture
/// the project builds for).
const TICKS_PER_SECOND: f64 = 100.0;

/// The roles and their measurement names, in a fixed order.
pub const THREAD_ROLE_MEASUREMENTS: [(&str, &str); 6] = [
    ("acquisition", "threads.acquisition_cpu_percent"),
    ("dsp", "threads.dsp_cpu_percent"),
    ("storage", "threads.storage_cpu_percent"),
    ("low_priority", "threads.low_priority_cpu_percent"),
    ("service", "threads.service_cpu_percent"),
    ("other", "threads.other_cpu_percent"),
];

/// The role of a thread from its name.
#[must_use]
pub fn role_of(name: &str) -> &'static str {
    let starts = |prefixes: &[&str]| prefixes.iter().any(|p| name.starts_with(p));
    if starts(&["swr-acq-"]) {
        "acquisition"
    } else if starts(&["swr-sig-", "swr-dec-"]) {
        "dsp"
    } else if name == "swr-storage" {
        "storage"
    } else if starts(&["swr-rec-", "swr-fft-", "swr-img-"]) {
        "low_priority"
    } else if name.starts_with("swr-") {
        "service"
    } else {
        "other"
    }
}

/// The CPU ticks (user plus system) of a `/proc/<pid>/task/<tid>/stat` line; `None` when it does
/// not have the expected shape. The name field may contain spaces and parentheses, so the fields
/// are counted after the last `)`.
#[must_use]
pub fn parse_stat(line: &str) -> Option<u64> {
    let rest = &line[line.rfind(')')? + 1..];
    let mut fields = rest.split_whitespace();
    // After the name: state (3), ppid (4) … utime is field 14 and stime field 15 of the line.
    let utime: u64 = fields.nth(11)?.parse().ok()?;
    let stime: u64 = fields.next()?.parse().ok()?;
    Some(utime + stime)
}

/// One thread: its name and its CPU ticks so far.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadTicks {
    /// Thread name (`comm`).
    pub name: String,
    /// User plus system ticks.
    pub ticks: u64,
}

/// Where the thread times come from; tests give recorded ones.
pub trait ThreadReader: Send {
    /// Every thread of the process.
    ///
    /// # Errors
    /// The system does not give the times.
    fn threads(&mut self) -> Result<Vec<ThreadTicks>, SourceFailure>;
}

/// The threads from `/proc/self/task` (Linux).
pub struct ProcThreads {
    root: PathBuf,
}

impl ProcThreads {
    /// The reader of this process.
    #[must_use]
    pub fn new() -> Self {
        Self {
            root: PathBuf::from("/proc/self/task"),
        }
    }
}

impl Default for ProcThreads {
    fn default() -> Self {
        Self::new()
    }
}

impl ThreadReader for ProcThreads {
    fn threads(&mut self) -> Result<Vec<ThreadTicks>, SourceFailure> {
        let entries = fs::read_dir(&self.root).map_err(|_| {
            SourceFailure::new("per-thread CPU time is not available on this system")
        })?;
        Ok(entries
            .filter_map(Result::ok)
            .take(4096)
            .filter_map(|entry| {
                let dir = entry.path();
                let name = fs::read_to_string(dir.join("comm")).ok()?;
                let ticks = parse_stat(&fs::read_to_string(dir.join("stat")).ok()?)?;
                Some(ThreadTicks {
                    name: name.trim().to_owned(),
                    ticks,
                })
            })
            .collect())
    }
}

/// The source: CPU percent of one core per role, over the interval since the previous sample.
pub struct ThreadCpuSource {
    reader: Box<dyn ThreadReader>,
    last: Option<(Instant, HashMap<&'static str, u64>)>,
}

impl ThreadCpuSource {
    /// A source over `reader`.
    #[must_use]
    pub fn new(reader: Box<dyn ThreadReader>) -> Self {
        Self { reader, last: None }
    }

    /// Takes one sample at `now` (tests drive the time).
    pub fn sample_at(&mut self, now: Instant) -> Result<Vec<Reading>, SourceFailure> {
        let threads = self.reader.threads()?;
        let mut ticks: HashMap<&'static str, u64> = HashMap::new();
        for thread in &threads {
            *ticks.entry(role_of(&thread.name)).or_default() += thread.ticks;
        }
        let previous = self.last.replace((now, ticks.clone()));
        Ok(THREAD_ROLE_MEASUREMENTS
            .iter()
            .map(|(role, name)| {
                let Some((then, before)) = &previous else {
                    // The first sample has no interval yet.
                    return Reading::unavailable(name);
                };
                let seconds = now.saturating_duration_since(*then).as_secs_f64();
                if seconds <= 0.0 {
                    return Reading::unavailable(name);
                }
                // A thread that ended takes its ticks with it: the difference is then kept at 0.
                let delta = ticks
                    .get(role)
                    .copied()
                    .unwrap_or(0)
                    .saturating_sub(before.get(role).copied().unwrap_or(0));
                #[allow(clippy::cast_precision_loss)] // ticks far below 2^52
                let percent = delta as f64 / TICKS_PER_SECOND / seconds * 100.0;
                Reading::calculated(name, Value::Number(percent))
            })
            .collect())
    }
}

impl MeasurementSource for ThreadCpuSource {
    fn id(&self) -> &'static str {
        "threads"
    }

    fn group(&self) -> IntervalGroup {
        IntervalGroup::Fast
    }

    fn specs(&self) -> Vec<MeasurementSpec> {
        THREAD_ROLE_MEASUREMENTS
            .iter()
            .map(|(_, name)| MeasurementSpec::new(name, "percent", true))
            .collect()
    }

    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        self.sample_at(Instant::now())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::source::Provenance;

    #[test]
    fn roles_come_from_the_thread_names() {
        assert_eq!(role_of("swr-acq-1"), "acquisition");
        assert_eq!(role_of("swr-sig-goes"), "dsp");
        assert_eq!(role_of("swr-dec-goes"), "dsp");
        assert_eq!(role_of("swr-storage"), "storage");
        assert_eq!(role_of("swr-rec-0"), "low_priority");
        assert_eq!(role_of("swr-dev-1"), "service");
        assert_eq!(role_of("satwebreceiver"), "other");
    }

    #[test]
    fn a_stat_line_gives_user_plus_system_ticks() {
        // A recorded line of a Raspberry Pi thread, with a name holding a space and a parenthesis.
        let line = "1234 (swr acq) x) S 1 1234 1234 0 -1 4194560 120 0 0 0 250 35 0 0 20 0 7 0 \
                    1000 0 0";
        assert_eq!(parse_stat(line), Some(285));
        assert_eq!(parse_stat("garbage"), None);
        assert_eq!(parse_stat("1 (a) S 1 2"), None);
    }

    struct Script(Vec<Vec<ThreadTicks>>);

    impl ThreadReader for Script {
        fn threads(&mut self) -> Result<Vec<ThreadTicks>, SourceFailure> {
            if self.0.is_empty() {
                return Err(SourceFailure::new("no more"));
            }
            Ok(self.0.remove(0))
        }
    }

    fn t(name: &str, ticks: u64) -> ThreadTicks {
        ThreadTicks {
            name: name.to_owned(),
            ticks,
        }
    }

    #[test]
    fn percent_per_role_over_the_interval() {
        let mut source = ThreadCpuSource::new(Box::new(Script(vec![
            vec![t("swr-acq-1", 100), t("swr-dev-1", 10), t("main", 5)],
            vec![t("swr-acq-1", 150), t("swr-dev-1", 12), t("main", 5)],
        ])));
        let start = Instant::now();
        let first = source.sample_at(start).unwrap_or_default();
        assert!(
            first
                .iter()
                .all(|r| r.provenance == Provenance::Unavailable)
        );
        let second = source
            .sample_at(start + Duration::from_secs(1))
            .unwrap_or_default();
        let value = |name: &str| {
            second
                .iter()
                .find(|r| r.name == name)
                .and_then(|r| r.value.as_ref())
                .and_then(Value::as_f64)
        };
        assert_eq!(value("threads.acquisition_cpu_percent"), Some(50.0));
        assert_eq!(value("threads.service_cpu_percent"), Some(2.0));
        assert_eq!(value("threads.other_cpu_percent"), Some(0.0));
        assert_eq!(value("threads.dsp_cpu_percent"), Some(0.0));
        assert!(source.sample_at(start + Duration::from_secs(2)).is_err());
    }
}
