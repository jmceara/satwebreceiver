// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::print_stdout,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

//! Measures the cost of the metrics history with synthetic data (task 406). Not part of the
//! product: it only exists to compare the store with the budgets of ADR-044 decision 8.
//!
//! The series are described by a file with one `name unit kind` line each (the answer of
//! `GET /api/v1/metrics/series` of a real station, reduced to those three columns); the values
//! are synthetic. A fake clock drives the real `MetricsHistory` over the real `Monitor` for the
//! given number of days at the real cadence (one tick every 5 seconds, a write every
//! `--flush-minutes`), so the sampling, the flushes and the files are the product's own; only the
//! time passes without waiting.
//!
//! ```text
//! cargo run --release -p swr-monitor --example series_bench -- \
//!     --series series.txt --dir /tmp/swr-bench --days 7 --flush-minutes 10
//! ```

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use swr_core::{OsFamily, Platform, PlatformDescription, PlatformInfo, ProfileOverrides};
use swr_monitor::{
    IntervalGroup, MeasurementKind, MeasurementSource, MeasurementSpec, MetricsHistory,
    MetricsSettings, Monitor, MonitorSettings, Query, Reading, SourceFailure, Value,
};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

struct Synthetic {
    names: Vec<(&'static str, &'static str, MeasurementKind)>,
    tick: u64,
}

impl MeasurementSource for Synthetic {
    fn id(&self) -> &'static str {
        "synthetic"
    }

    fn group(&self) -> IntervalGroup {
        IntervalGroup::Fast
    }

    fn specs(&self) -> Vec<MeasurementSpec> {
        self.names
            .iter()
            .map(|(name, unit, kind)| {
                let spec = MeasurementSpec::new(name, unit, true);
                if *kind == MeasurementKind::Counter {
                    spec.counter()
                } else {
                    spec
                }
            })
            .collect()
    }

    #[allow(clippy::cast_precision_loss)]
    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        self.tick += 1;
        let t = self.tick as f64;
        Ok(self
            .names
            .iter()
            .enumerate()
            .map(|(i, (name, _, kind))| {
                let phase = i as f64;
                let value = if *kind == MeasurementKind::Counter {
                    Value::Number(t * (1.0 + phase / 10.0))
                } else {
                    Value::Number(50.0 + 40.0 * (t / 120.0 + phase).sin())
                };
                Reading::measured(name, value)
            })
            .collect())
    }
}

fn resident_bytes() -> u64 {
    let Ok(mut system) = System::new() else {
        return 0;
    };
    let pid = Pid::from_u32(std::process::id());
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::everything(),
    );
    system.process(pid).map_or(0, sysinfo::Process::memory)
}

fn dir_bytes(dir: &std::path::Path) -> u64 {
    std::fs::read_dir(dir).map_or(0, |entries| {
        entries
            .filter_map(Result::ok)
            .filter_map(|e| e.metadata().ok())
            .map(|m| m.len())
            .sum()
    })
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn leak(text: &str) -> &'static str {
    Box::leak(text.to_owned().into_boxed_str())
}

fn percentile(sorted: &[f64], fraction: f64) -> f64 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    let index = ((sorted.len() as f64 - 1.0) * fraction).round() as usize;
    sorted.get(index).copied().unwrap_or(0.0)
}

#[allow(clippy::too_many_lines, clippy::cast_precision_loss)]
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let series_file = arg(&args, "--series").expect("--series FILE");
    let dir = PathBuf::from(arg(&args, "--dir").expect("--dir DIR"));
    let days: u64 = arg(&args, "--days").map_or(7, |v| v.parse().expect("--days N"));
    let flush_minutes: u32 =
        arg(&args, "--flush-minutes").map_or(10, |v| v.parse().expect("--flush-minutes N"));
    let names: Vec<_> = std::fs::read_to_string(&series_file)
        .expect("series file")
        .lines()
        .filter_map(|line| {
            // The unit may be empty: the name is the first word and the kind the last.
            let parts: Vec<&str> = line.split_whitespace().collect();
            let (name, kind) = (*parts.first()?, *parts.last()?);
            let unit = if parts.len() > 2 { parts[1] } else { "" };
            let kind = if kind == "counter" {
                MeasurementKind::Counter
            } else {
                MeasurementKind::Gauge
            };
            Some((leak(name), leak(unit), kind))
        })
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    let metrics_dir = dir.join("metrics");

    let platform = Platform::from_description(
        PlatformDescription::from_identification(
            PlatformInfo::new(None, None, std::env::consts::ARCH, None),
            if cfg!(windows) {
                OsFamily::Windows
            } else {
                OsFamily::Linux
            },
        ),
        &ProfileOverrides::new(),
    );
    let monitor = Monitor::new(MonitorSettings::from_profile(platform.profile()));
    monitor
        .register(Box::new(Synthetic {
            names: names.clone(),
            tick: 0,
        }))
        .expect("register");

    let start: u64 = 1_800_000_000 / 86_400 * 86_400;
    let clock = Arc::new(AtomicU64::new(start));
    let reader = Arc::clone(&clock);
    let history = MetricsHistory::new(
        metrics_dir.clone(),
        Arc::new(move || MetricsSettings::new(true, flush_minutes, 7)),
        Arc::new(move || reader.load(Ordering::SeqCst)),
    );

    let before = resident_bytes();
    let ticks = days * 86_400 / 5;
    let mut tick_micros: Vec<f64> = Vec::with_capacity(usize::try_from(ticks).unwrap_or(0));
    let mut flush_micros: Vec<f64> = Vec::new();
    let mut written_after_day: Vec<u64> = Vec::new();
    let began = Instant::now();
    for i in 0..ticks {
        let now = start + i * 5;
        clock.store(now, Ordering::SeqCst);
        monitor.sample_group(IntervalGroup::Fast);
        let flushes_before = history.info().flush.flushes;
        let tick_started = Instant::now();
        history.tick(&monitor, now);
        let elapsed = tick_started.elapsed();
        let micros = elapsed.as_secs_f64() * 1e6;
        if history.info().flush.flushes > flushes_before {
            flush_micros.push(micros);
        } else {
            tick_micros.push(micros);
        }
        if (i + 1) % (86_400 / 5) == 0 {
            written_after_day.push(history.info().flush.total_bytes);
        }
    }
    let simulated = began.elapsed();
    let after = resident_bytes();
    let info = history.info();

    tick_micros.sort_by(f64::total_cmp);
    flush_micros.sort_by(f64::total_cmp);
    let mean_tick = tick_micros.iter().sum::<f64>() / tick_micros.len().max(1) as f64;
    let flush_mean = flush_micros.iter().sum::<f64>() / flush_micros.len().max(1) as f64;
    println!(
        "series in the file: {}; kept: {}",
        names.len(),
        history.series().len()
    );
    println!("dropped (store full): {:?}", history.dropped_names());
    println!(
        "simulated: {days} days, {ticks} ticks, flush every {flush_minutes} min, wall {simulated:.1?}"
    );
    println!(
        "tick (no write): mean {mean_tick:.1} us, p50 {:.1}, p99 {:.1}, max {:.1}; at one tick every 5 s = {:.4} % of one core",
        percentile(&tick_micros, 0.5),
        percentile(&tick_micros, 0.99),
        tick_micros.last().copied().unwrap_or(0.0),
        mean_tick / 5e6 * 100.0
    );
    println!(
        "tick with a write: {} writes, mean {flush_mean:.0} us, p99 {:.0}, max {:.0}",
        flush_micros.len(),
        percentile(&flush_micros, 0.99),
        flush_micros.last().copied().unwrap_or(0.0)
    );
    let total_us: f64 = tick_micros.iter().chain(flush_micros.iter()).sum();
    println!(
        "all ticks together: {:.3} % of one core at the real cadence",
        total_us / (ticks as f64 * 5e6) * 100.0
    );
    println!(
        "memory: rings {} bytes ({:.2} MiB); resident before {} kB, after {} kB, growth {} kB",
        history.ring_bytes(),
        history.ring_bytes() as f64 / 1_048_576.0,
        before / 1024,
        after / 1024,
        after.saturating_sub(before) / 1024
    );
    let on_disk = dir_bytes(&metrics_dir);
    let per_day = if written_after_day.is_empty() {
        0
    } else {
        info.flush.total_bytes / written_after_day.len() as u64
    };
    println!(
        "disk: {} writes, {} bytes written in {days} days = {} bytes (about {:.2} MB) a day; frame of the last write {} bytes; {} bytes in {} file(s) now",
        info.flush.flushes,
        info.flush.total_bytes,
        per_day,
        per_day as f64 / 1e6,
        info.flush.last_bytes,
        on_disk,
        std::fs::read_dir(&metrics_dir).map_or(0, Iterator::count)
    );
    println!(
        "writes a day: {:.1}; failures: {}",
        info.flush.flushes as f64 / days as f64,
        info.flush.failures
    );

    // The API reads: seven series, every range, with and without the comparison.
    let seven: Vec<&str> = names.iter().take(7).map(|(n, ..)| *n).collect();
    let now = start + ticks * 5;
    for (label, seconds) in [
        ("15m", 900_u64),
        ("1h", 3_600),
        ("6h", 21_600),
        ("24h", 86_400),
        ("7d", 604_800),
    ] {
        for compare in [false, true] {
            let mut took: Vec<f64> = (0..30)
                .map(|_| {
                    let started = Instant::now();
                    let answer = history.query(&Query {
                        names: &seven,
                        from: now - seconds,
                        to: now,
                        max_points: 720,
                        compare,
                    });
                    assert!(!answer.series.is_empty());
                    started.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            took.sort_by(f64::total_cmp);
            println!(
                "read 7 series {label:>3}{}: p50 {:.2} ms, max {:.2} ms",
                if compare { " +compare" } else { "         " },
                percentile(&took, 0.5),
                took.last().copied().unwrap_or(0.0)
            );
        }
    }

    // The restore at the next start.
    let restored = MetricsHistory::new(
        metrics_dir,
        Arc::new(move || MetricsSettings::new(true, flush_minutes, 7)),
        Arc::new(move || now),
    );
    let before_restore = resident_bytes();
    let restoring = Instant::now();
    let report = restored.restore();
    println!(
        "restore: {:.1?} for {} frames in {} file(s); resident growth {} kB",
        restoring.elapsed(),
        report.frames,
        report.files,
        resident_bytes().saturating_sub(before_restore) / 1024
    );
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        for line in status
            .lines()
            .filter(|l| l.starts_with("VmHWM") || l.starts_with("VmRSS"))
        {
            println!("process {line}");
        }
    }
    let _ = Duration::ZERO;
}
