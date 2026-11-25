// SPDX-License-Identifier: GPL-3.0-or-later

//! What the campaign records about the machine it runs on, and the CPU clocks it reads. Nothing
//! here uses `unsafe` or a native call: Linux reads `/proc`, Windows asks PowerShell for the
//! process CPU time. An item that cannot be read is absent, never guessed.

use std::fs;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::json::Json;

/// The machine the campaign ran on. No host name or address is recorded, only the label the
/// operator gave (`SWR_HW_HOST`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostInfo {
    /// Operator's label of the machine ("raspberry-pi-4", "dev-pc").
    pub label: String,
    /// Operating system family (`std::env::consts::OS`).
    pub os: String,
    /// CPU architecture (`std::env::consts::ARCH`).
    pub arch: String,
    /// Operating system version, as the system reports it.
    pub os_version: String,
    /// CPU or board model, as the system reports it.
    pub cpu: String,
    /// Logical CPUs available to the process.
    pub logical_cpus: usize,
}

impl HostInfo {
    /// Reads the machine.
    #[must_use]
    pub fn detect(label: &str) -> Self {
        Self {
            label: label.to_owned(),
            os: std::env::consts::OS.to_owned(),
            arch: std::env::consts::ARCH.to_owned(),
            os_version: os_version(),
            cpu: cpu_model(),
            logical_cpus: std::thread::available_parallelism().map_or(0, usize::from),
        }
    }

    pub(super) fn to_json(&self) -> Json {
        Json::object([
            ("label", Json::string(&self.label)),
            ("os", Json::string(&self.os)),
            ("arch", Json::string(&self.arch)),
            ("osVersion", Json::string(&self.os_version)),
            ("cpu", Json::string(&self.cpu)),
            ("logicalCpus", Json::Int(self.logical_cpus as u64)),
        ])
    }
}

fn read_trimmed(path: &str) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|text| {
            text.trim_matches(|c: char| c.is_whitespace() || c == '\0')
                .to_owned()
        })
        .filter(|text| !text.is_empty())
}

fn run_text(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

fn os_version() -> String {
    if cfg!(target_os = "linux") {
        let name = read_trimmed("/etc/os-release")
            .and_then(|text| {
                text.lines()
                    .find_map(|l| l.strip_prefix("PRETTY_NAME="))
                    .map(|v| v.trim_matches('"').to_owned())
            })
            .unwrap_or_else(|| "Linux".to_owned());
        let kernel = read_trimmed("/proc/sys/kernel/osrelease").unwrap_or_default();
        format!("{name}, kernel {kernel}")
    } else if cfg!(windows) {
        run_text("cmd", &["/C", "ver"]).unwrap_or_else(|| "Windows".to_owned())
    } else {
        std::env::consts::OS.to_owned()
    }
}

fn cpu_model() -> String {
    if cfg!(target_os = "linux") {
        if let Some(board) = read_trimmed("/proc/device-tree/model") {
            return board;
        }
        if let Some(info) = read_trimmed("/proc/cpuinfo")
            && let Some(model) = info.lines().find_map(|l| {
                let (key, value) = l.split_once(':')?;
                (key.trim() == "model name").then(|| value.trim().to_owned())
            })
        {
            return model;
        }
        String::new()
    } else {
        std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_default()
    }
}

/// CPU time the process and the calling thread have used.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct CpuTimes {
    /// Every thread of the process (the driver's transfer threads included).
    pub process: Option<Duration>,
    /// The calling thread only (Linux).
    pub thread: Option<Duration>,
}

/// Clock ticks per second of the `/proc` CPU fields: 100 on every Linux architecture this project
/// supports (`USER_HZ`).
const USER_HZ: f64 = 100.0;

fn proc_stat_cpu(path: &str) -> Option<Duration> {
    let text = fs::read_to_string(path).ok()?;
    // The command name may contain spaces and parentheses: the fields start after the last `)`.
    let rest = &text[text.rfind(')')? + 1..];
    let fields: Vec<&str> = rest.split_whitespace().collect();
    // After the name: state is field 0, utime 11, stime 12.
    let ticks = fields.get(11)?.parse::<u64>().ok()? + fields.get(12)?.parse::<u64>().ok()?;
    Some(Duration::from_secs_f64(ticks as f64 / USER_HZ))
}

pub(super) fn cpu_times() -> CpuTimes {
    if cfg!(target_os = "linux") {
        CpuTimes {
            process: proc_stat_cpu("/proc/self/stat"),
            thread: proc_stat_cpu("/proc/thread-self/stat"),
        }
    } else if cfg!(windows) {
        let script = format!(
            "(Get-Process -Id {}).TotalProcessorTime.TotalMilliseconds",
            std::process::id()
        );
        let process = run_text(
            "powershell",
            &["-NoProfile", "-NonInteractive", "-Command", &script],
        )
        .and_then(|text| text.replace(',', ".").parse::<f64>().ok())
        .map(|ms| Duration::from_secs_f64(ms / 1000.0));
        CpuTimes {
            process,
            thread: None,
        }
    } else {
        CpuTimes::default()
    }
}

/// UTC date and time of now as `(year, month, day, hour, minute, second)`.
pub(super) fn utc_now() -> (i64, u32, u32, u32, u32, u32) {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    civil_from_unix(seconds)
}

/// Civil date of a Unix time (days-from-civil algorithm of H. Hinnant, proleptic Gregorian).
pub(super) fn civil_from_unix(seconds: u64) -> (i64, u32, u32, u32, u32, u32) {
    let days = i64::try_from(seconds / 86_400).unwrap_or(0);
    let rem = u32::try_from(seconds % 86_400).unwrap_or(0);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = u32::try_from(doy - (153 * mp + 2) / 5 + 1).unwrap_or(1);
    let month = u32::try_from(if mp < 10 { mp + 3 } else { mp - 9 }).unwrap_or(1);
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day, rem / 3_600, rem % 3_600 / 60, rem % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unix_time_converts_to_the_civil_date() {
        assert_eq!(civil_from_unix(0), (1970, 1, 1, 0, 0, 0));
        // 2026-11-25 18:51:57 UTC.
        assert_eq!(civil_from_unix(1_795_632_717), (2026, 11, 25, 18, 51, 57));
        // A leap day.
        assert_eq!(civil_from_unix(1_709_164_800), (2024, 2, 29, 0, 0, 0));
    }

    #[test]
    fn the_host_is_described_without_a_network_identity() {
        let host = HostInfo::detect("test-host");
        assert_eq!(host.label, "test-host");
        assert_eq!(host.os, std::env::consts::OS);
        assert!(host.logical_cpus >= 1);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_cpu_clocks_are_read_from_proc() {
        let times = cpu_times();
        assert!(times.process.is_some());
        assert!(times.thread.is_some());
    }
}
