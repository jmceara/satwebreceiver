// SPDX-License-Identifier: GPL-3.0-or-later

//! The campaign result: its parts, the JSON result file and the Markdown rows.

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::host::HostInfo;
use super::json::Json;

/// Gaps of the test counter that a run may show without having lost a sample.
const START_UP_COUNTER_GAPS: u64 = 1;

/// Result of one step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Done and as expected.
    Passed,
    /// Done and not as expected; the text says what was observed.
    Failed(String),
    /// Not done; the text says why (no operator hook, unit without the feature).
    NotRun(String),
}

impl Outcome {
    fn label(&self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed(_) => "failed",
            Self::NotRun(_) => "not run",
        }
    }

    fn detail(&self) -> Option<&str> {
        match self {
            Self::Passed => None,
            Self::Failed(text) | Self::NotRun(text) => Some(text),
        }
    }
}

/// A step of the campaign other than the streaming runs: connect cycles, Bias-T, unplug.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// Stable name (`connect_cycles`, `bias_tee`, `unplug_replug`).
    pub name: String,
    /// Its result.
    pub outcome: Outcome,
    /// What was observed, one line each.
    pub notes: Vec<String>,
}

impl Step {
    fn to_json(&self) -> Json {
        Json::object([
            ("name", Json::string(&self.name)),
            ("outcome", Json::string(self.outcome.label())),
            ("detail", Json::optional_string(self.outcome.detail())),
            (
                "notes",
                Json::Array(self.notes.iter().map(Json::string).collect()),
            ),
        ])
    }
}

/// The contract suite on the unit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContractSummary {
    /// Assertions evaluated.
    pub checks: usize,
    /// One line per violation.
    pub violations: Vec<String>,
}

/// What the unit declared.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CapabilitySummary {
    /// Capabilities revision.
    pub revision: u32,
    /// Frequency range or list, as text.
    pub frequencies: String,
    /// Sample rates, as text.
    pub sample_rates: String,
    /// Stream formats.
    pub formats: Vec<String>,
    /// Gain model, as text.
    pub gain: String,
    /// AGC modes.
    pub agc_modes: Vec<String>,
    /// Bias-T support, as text.
    pub bias_tee: String,
    /// Whether the unit reports a temperature.
    pub temperature_sensor: bool,
}

/// One sustained streaming run: one sample rate in one format.
#[derive(Clone, Debug, PartialEq)]
pub struct StreamRun {
    /// Format delivered.
    pub format: String,
    /// Rate asked for, in samples per second.
    pub requested_rate: u64,
    /// Rate the unit applied.
    pub applied_rate: u64,
    /// Duration of the run, in seconds.
    pub seconds: f64,
    /// Samples read.
    pub samples: u64,
    /// Samples the applied rate predicts for the duration.
    pub nominal: u64,
    /// Samples the reads reported lost.
    pub reported_lost: u64,
    /// Growth of the status counter of loss reported by the library (events), when present.
    pub library_loss_events: Option<u64>,
    /// Growth of the status counter of loss detected by the driver (events), when present.
    pub driver_loss_events: Option<u64>,
    /// Reads that carried a discontinuity mark.
    pub discontinuities: u64,
    /// Reads that timed out.
    pub timeouts: u64,
    /// Longest wait between two successful reads, in milliseconds.
    pub max_gap_ms: f64,
    /// Gaps of the test counter (a unit with a test mode), loss the library cannot report.
    pub counter_gaps: Option<u64>,
    /// CPU of the process (every thread, the driver's transfer threads included) as a percentage
    /// of one core, when the host can tell.
    pub process_cpu_percent: Option<f64>,
    /// CPU of the reading thread as a percentage of one core, when the host can tell.
    pub reader_cpu_percent: Option<f64>,
    /// Temperature at the end of the run, in degrees Celsius, when the unit reports it.
    pub temperature_c: Option<f64>,
    /// Code of the last error the unit's status held at the end of the run (USB and transfer
    /// errors the driver recorded without ending the stream), when there was one.
    pub driver_error: Option<String>,
    /// Why the run ended early or failed, when it did.
    pub error: Option<String>,
}

impl StreamRun {
    /// Samples read as a percentage of the nominal count.
    #[must_use]
    pub fn percent_of_nominal(&self) -> f64 {
        if self.nominal == 0 {
            0.0
        } else {
            100.0 * self.samples as f64 / self.nominal as f64
        }
    }

    /// Whether the run delivered at least 99 % of the nominal count and no loss showed anywhere.
    /// One gap of the test counter is tolerated: the first buffer after the start of an RTL2832U
    /// stream is not continuous with the counter (seen on the RTL-SDR Blog V3 at every rate from
    /// 900 001 S/s, `docs/hardware/rtl-sdr.md#real-hardware-tests`).
    #[must_use]
    pub fn lossless(&self) -> bool {
        self.error.is_none()
            && self.percent_of_nominal() >= 99.0
            && self.reported_lost == 0
            && self.library_loss_events.unwrap_or(0) == 0
            && self.driver_loss_events.unwrap_or(0) == 0
            && self.counter_gaps.unwrap_or(0) <= START_UP_COUNTER_GAPS
    }

    fn to_json(&self) -> Json {
        Json::object([
            ("format", Json::string(&self.format)),
            ("requestedRate", Json::Int(self.requested_rate)),
            ("appliedRate", Json::Int(self.applied_rate)),
            ("seconds", Json::Real(self.seconds)),
            ("samples", Json::Int(self.samples)),
            ("nominal", Json::Int(self.nominal)),
            ("percentOfNominal", Json::Real(self.percent_of_nominal())),
            ("reportedLost", Json::Int(self.reported_lost)),
            (
                "libraryLossEvents",
                Json::optional_int(self.library_loss_events),
            ),
            (
                "driverLossEvents",
                Json::optional_int(self.driver_loss_events),
            ),
            ("discontinuities", Json::Int(self.discontinuities)),
            ("timeouts", Json::Int(self.timeouts)),
            ("maxGapMs", Json::Real(self.max_gap_ms)),
            ("counterGaps", Json::optional_int(self.counter_gaps)),
            (
                "processCpuPercent",
                Json::optional_real(self.process_cpu_percent),
            ),
            (
                "readerCpuPercent",
                Json::optional_real(self.reader_cpu_percent),
            ),
            ("temperatureC", Json::optional_real(self.temperature_c)),
            (
                "driverError",
                Json::optional_string(self.driver_error.as_deref()),
            ),
            ("lossless", Json::Bool(self.lossless())),
            ("error", Json::optional_string(self.error.as_deref())),
        ])
    }
}

/// One setting applied and read back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoundTrip {
    /// What was set (`frequency`, `gain`, `sample_rate`, `agc`).
    pub setting: String,
    /// The value asked for, as text.
    pub requested: String,
    /// The value the unit reported applied, as text; the error code when it refused.
    pub applied: String,
    /// Whether the unit accepted it and its status shows the value it returned.
    pub consistent: bool,
}

impl RoundTrip {
    fn to_json(&self) -> Json {
        Json::object([
            ("setting", Json::string(&self.setting)),
            ("requested", Json::string(&self.requested)),
            ("applied", Json::string(&self.applied)),
            ("consistent", Json::Bool(self.consistent)),
        ])
    }
}

/// The result of a campaign on one unit.
#[derive(Clone, Debug, PartialEq)]
pub struct CampaignReport {
    /// Start time, UTC, `YYYY-MM-DDThh:mm:ssZ`.
    pub started: String,
    /// Driver identifier.
    pub driver: String,
    /// Manufacturer the unit reported.
    pub manufacturer: String,
    /// Model the unit reported.
    pub model: String,
    /// Serial number masked to its last four characters.
    pub serial: Option<String>,
    /// Whether the unit is simulated.
    pub simulated: bool,
    /// The machine.
    pub host: HostInfo,
    /// Library version, as the operator declared it (`SWR_HW_LIBRARY`).
    pub library: Option<String>,
    /// Firmware, as the operator declared it (`SWR_HW_FIRMWARE`).
    pub firmware: Option<String>,
    /// What the unit declared.
    pub capabilities: CapabilitySummary,
    /// The contract suite, when it was run.
    pub contract: Option<ContractSummary>,
    /// Streaming runs.
    pub streams: Vec<StreamRun>,
    /// Setting round trips.
    pub round_trips: Vec<RoundTrip>,
    /// The other steps.
    pub steps: Vec<Step>,
    /// Free notes (antenna state, load).
    pub notes: Vec<String>,
}

impl CampaignReport {
    /// Whether nothing failed: the contract suite has no violation, no step failed, no streaming
    /// run ended in error and every setting round trip was consistent. A lossy run is not a
    /// failure: its loss is the measurement.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.failures().is_empty()
    }

    /// What failed, one line each.
    #[must_use]
    pub fn failures(&self) -> Vec<String> {
        let mut failures = Vec::new();
        if let Some(contract) = &self.contract {
            if contract.checks == 0 {
                failures.push("contract suite: no check ran".to_owned());
            }
            failures.extend(contract.violations.iter().map(|v| format!("contract: {v}")));
        }
        for step in &self.steps {
            if let Outcome::Failed(why) = &step.outcome {
                failures.push(format!("{}: {why}", step.name));
            }
        }
        for run in &self.streams {
            if let Some(error) = &run.error {
                failures.push(format!(
                    "stream {} at {} S/s: {error}",
                    run.format, run.requested_rate
                ));
            }
        }
        for trip in self.round_trips.iter().filter(|t| !t.consistent) {
            failures.push(format!(
                "round trip {}: asked {}, got {}",
                trip.setting, trip.requested, trip.applied
            ));
        }
        failures
    }

    /// The rates (with their format) that streamed without loss.
    #[must_use]
    pub fn lossless_rates(&self) -> Vec<(String, u64)> {
        self.streams
            .iter()
            .filter(|r| r.lossless())
            .map(|r| (r.format.clone(), r.applied_rate))
            .collect()
    }

    /// The JSON result.
    #[must_use]
    pub fn to_json(&self) -> Json {
        let contract = self.contract.as_ref().map_or(Json::Null, |c| {
            Json::object([
                ("checks", Json::Int(c.checks as u64)),
                (
                    "violations",
                    Json::Array(c.violations.iter().map(Json::string).collect()),
                ),
            ])
        });
        let caps = &self.capabilities;
        Json::object([
            ("schema", Json::string("swr-hardware-campaign/1")),
            ("started", Json::string(&self.started)),
            ("passed", Json::Bool(self.passed())),
            (
                "failures",
                Json::Array(self.failures().iter().map(Json::string).collect()),
            ),
            (
                "device",
                Json::object([
                    ("driver", Json::string(&self.driver)),
                    ("manufacturer", Json::string(&self.manufacturer)),
                    ("model", Json::string(&self.model)),
                    ("serial", Json::optional_string(self.serial.as_deref())),
                    ("simulated", Json::Bool(self.simulated)),
                    ("library", Json::optional_string(self.library.as_deref())),
                    ("firmware", Json::optional_string(self.firmware.as_deref())),
                ]),
            ),
            ("host", self.host.to_json()),
            (
                "capabilities",
                Json::object([
                    ("revision", Json::Int(u64::from(caps.revision))),
                    ("frequencies", Json::string(&caps.frequencies)),
                    ("sampleRates", Json::string(&caps.sample_rates)),
                    (
                        "formats",
                        Json::Array(caps.formats.iter().map(Json::string).collect()),
                    ),
                    ("gain", Json::string(&caps.gain)),
                    (
                        "agcModes",
                        Json::Array(caps.agc_modes.iter().map(Json::string).collect()),
                    ),
                    ("biasTee", Json::string(&caps.bias_tee)),
                    ("temperatureSensor", Json::Bool(caps.temperature_sensor)),
                ]),
            ),
            ("contractSuite", contract),
            (
                "streams",
                Json::Array(self.streams.iter().map(StreamRun::to_json).collect()),
            ),
            (
                "roundTrips",
                Json::Array(self.round_trips.iter().map(RoundTrip::to_json).collect()),
            ),
            (
                "steps",
                Json::Array(self.steps.iter().map(Step::to_json).collect()),
            ),
            (
                "notes",
                Json::Array(self.notes.iter().map(Json::string).collect()),
            ),
        ])
    }

    /// The file name of the result: `<date>-<driver>-<serial tail>-<host label>.json`, with
    /// characters outside letters, digits and `-` replaced.
    #[must_use]
    pub fn file_name(&self) -> String {
        let clean = |text: &str| -> String {
            text.chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .collect::<String>()
                .trim_matches('-')
                .to_ascii_lowercase()
        };
        let date = self.started.get(..10).unwrap_or("unknown-date");
        let time = self.started.get(11..19).unwrap_or("").replace(':', "");
        let serial = self.serial.as_deref().map_or_else(String::new, clean);
        let mut name = format!("{date}-{time}-{}", clean(&self.driver));
        if !serial.is_empty() {
            name.push('-');
            name.push_str(&serial);
        }
        name.push('-');
        name.push_str(&clean(&self.host.label));
        name.push_str(".json");
        name
    }

    /// Writes the JSON result into `dir` (created when missing) and returns its path.
    ///
    /// # Errors
    ///
    /// The I/O error of creating the directory or writing the file.
    pub fn write_json(&self, dir: &Path) -> io::Result<PathBuf> {
        fs::create_dir_all(dir)?;
        let path = dir.join(self.file_name());
        fs::write(&path, self.to_json().render())?;
        Ok(path)
    }

    /// The report as Markdown: the identification line and the table of streaming runs, for the
    /// device documents.
    #[must_use]
    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "{} {} ({}), serial {}, firmware {}, library {}; host {} ({} {}), {}",
            self.manufacturer,
            self.model,
            self.driver,
            self.serial.as_deref().unwrap_or("none"),
            self.firmware.as_deref().unwrap_or("not declared"),
            self.library.as_deref().unwrap_or("not declared"),
            self.host.label,
            self.host.os,
            self.host.arch,
            self.started
        );
        out.push('\n');
        out.push_str(
            "| Format | Rate (S/s) | Samples vs nominal | Lost (reads / library / driver) | Counter gaps | Max read gap | CPU process / reader |\n|---|---|---|---|---|---|---|\n",
        );
        for run in &self.streams {
            let opt = |v: Option<u64>| v.map_or_else(|| "n/a".to_owned(), |v| v.to_string());
            let cpu = |v: Option<f64>| v.map_or_else(|| "n/a".to_owned(), |v| format!("{v:.1} %"));
            let _ = writeln!(
                out,
                "| {} | {} | {:.2} % | {} / {} / {} | {} | {:.0} ms | {} / {} |",
                run.format,
                run.applied_rate,
                run.percent_of_nominal(),
                run.reported_lost,
                opt(run.library_loss_events),
                opt(run.driver_loss_events),
                opt(run.counter_gaps),
                run.max_gap_ms,
                cpu(run.process_cpu_percent),
                cpu(run.reader_cpu_percent),
            );
        }
        out.push('\n');
        for step in &self.steps {
            let _ = writeln!(
                out,
                "- {}: {}{}",
                step.name,
                step.outcome.label(),
                step.outcome
                    .detail()
                    .map_or_else(String::new, |d| format!(" ({d})"))
            );
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(samples: u64, nominal: u64) -> StreamRun {
        StreamRun {
            format: "cs16".into(),
            requested_rate: 3_000_000,
            applied_rate: 3_000_000,
            seconds: 5.0,
            samples,
            nominal,
            reported_lost: 0,
            library_loss_events: Some(0),
            driver_loss_events: Some(0),
            discontinuities: 0,
            timeouts: 0,
            max_gap_ms: 12.0,
            counter_gaps: None,
            process_cpu_percent: Some(10.0),
            reader_cpu_percent: None,
            temperature_c: None,
            driver_error: None,
            error: None,
        }
    }

    #[test]
    fn a_run_is_lossless_only_with_the_nominal_count_and_no_loss_anywhere() {
        assert!(run(15_000_000, 15_000_000).lossless());
        assert!(!run(14_000_000, 15_000_000).lossless());
        let mut lossy = run(15_000_000, 15_000_000);
        lossy.driver_loss_events = Some(2);
        assert!(!lossy.lossless());
        let mut gaps = run(15_000_000, 15_000_000);
        gaps.counter_gaps = Some(1);
        assert!(gaps.lossless(), "one start-up gap is tolerated");
        gaps.counter_gaps = Some(2);
        assert!(!gaps.lossless());
    }
}
