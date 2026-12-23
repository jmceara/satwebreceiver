// SPDX-License-Identifier: GPL-3.0-or-later

//! The contract suite: one unit of a driver checked against the device contract, driven by the
//! capabilities the unit declares. Violations are collected, never panicked, so that a test can
//! assert which checks fail (the broken stub proves that violations are detected).

use std::collections::BTreeSet;
use std::fmt;
use std::time::{Duration, Instant};

use swr_core::{Cf32, Cs16, Cu8, SampleFormat};

use super::negative_cases::{CaseCommand, Expected, negative_cases};
use crate::contract::{
    AgcSetting, Capabilities, ConnectionState, Device, DeviceDescriptor, DeviceSetting,
    DeviceSettings, DriverEntryPoint, GainLevel, GainMode, GainScale, Hertz, LossOrigin,
    RemoteEndpoint, SampleBuffer, SamplesPerSecond, StageGain, StreamError, StreamReader,
    StreamState, ValueSet, check_capabilities,
};
use crate::error::SdrHalError;

/// Extra time a read may take beyond its timeout before the suite reports it (generous, for
/// slow CI runners).
const TIMEOUT_TOLERANCE: Duration = Duration::from_secs(2);

/// One driver unit under test and what the suite may do with it.
#[derive(Clone, Debug)]
pub struct ContractTarget {
    /// Name of the target in the report.
    pub name: String,
    /// The driver's entry point: the device factory of the suite.
    pub entry_point: DriverEntryPoint,
    /// The unit to open; Discovery must report it (a local unit).
    pub unit: DeviceDescriptor,
    /// The endpoint of a remote source (contract 1.2): the suite then opens it with
    /// `connect_remote`, and expects Discovery to report nothing and Connect by descriptor to be
    /// `DeviceNotFound`.
    pub remote: Option<RemoteEndpoint>,
    /// Whether a second Connect of the same unit can be attempted (it must then be busy).
    pub exclusive_open_testable: bool,
    /// Timeout of each read.
    pub read_timeout: Duration,
    /// Successful reads per stream.
    pub reads_per_stream: usize,
    /// Capacity of the read buffer, in samples.
    pub block_samples: usize,
}

impl ContractTarget {
    /// A target with the defaults: exclusive open tested, 2 s read timeout, 8 reads of 4096
    /// samples per stream.
    #[must_use]
    pub fn new(name: &str, entry_point: DriverEntryPoint, unit: &DeviceDescriptor) -> Self {
        Self {
            name: name.to_owned(),
            entry_point,
            unit: unit.clone(),
            remote: None,
            exclusive_open_testable: true,
            read_timeout: Duration::from_secs(2),
            reads_per_stream: 8,
            block_samples: 4_096,
        }
    }

    /// A target for a remote source (contract 1.2, task 281): the unit is the endpoint's
    /// descriptor; the other defaults are those of [`ContractTarget::new`].
    #[must_use]
    pub fn remote(name: &str, entry_point: DriverEntryPoint, endpoint: &RemoteEndpoint) -> Self {
        Self {
            remote: Some(endpoint.clone()),
            ..Self::new(name, entry_point, &endpoint.descriptor())
        }
    }

    fn connect(&self) -> Result<Box<dyn Device>, SdrHalError> {
        match &self.remote {
            Some(endpoint) => self.entry_point.connect_remote(endpoint),
            None => self.entry_point.connect(&self.unit),
        }
    }
}

/// A check the unit failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    /// Stable name of the check (`exclusive_open`, `configure_atomic`, `sequence`, …).
    pub check: &'static str,
    /// What was observed.
    pub detail: String,
}

/// Result of the suite for one target.
#[derive(Clone, Debug, Default)]
pub struct ContractReport {
    /// Name of the target.
    pub target: String,
    /// Assertions evaluated.
    pub checks: usize,
    /// Assertions that failed.
    pub violations: Vec<Violation>,
}

impl ContractReport {
    /// Whether every check passed.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.violations.is_empty() && self.checks > 0
    }

    /// Whether the named check failed at least once.
    #[must_use]
    pub fn violated(&self, check: &str) -> bool {
        self.violations.iter().any(|v| v.check == check)
    }
}

impl fmt::Display for ContractReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "contract suite for {}: {} checks, {} violations",
            self.target,
            self.checks,
            self.violations.len()
        )?;
        for v in &self.violations {
            writeln!(f, "  [{}] {}", v.check, v.detail)?;
        }
        Ok(())
    }
}

/// Runs the whole suite against one target. The unit must be free when the suite starts; the
/// suite leaves it closed.
#[must_use]
pub fn run_contract_suite(target: &ContractTarget) -> ContractReport {
    let mut suite = Suite {
        target,
        report: ContractReport {
            target: target.name.clone(),
            ..ContractReport::default()
        },
    };
    suite.discovery();
    suite.open_and_close();
    suite.exclusive_open();
    suite.unconfigured();
    if let Some(device) = suite.open("connect") {
        let caps = device.capabilities().clone();
        drop(device);
        match baseline(&caps) {
            Some(base) => {
                suite.configure(&base);
                suite.setters(&base);
                suite.unsupported_features(&base);
                suite.rejections(&base);
                for format in caps.formats.iter().map(|f| f.format) {
                    suite.stream(&base, format, format == base.format);
                }
                suite.stream_end_on_disconnect(&base);
            }
            None => suite.violation("capabilities", "no baseline settings can be built"),
        }
    }
    suite.report
}

struct Suite<'a> {
    target: &'a ContractTarget,
    report: ContractReport,
}

/// Owned read buffers, one per format.
struct Buffers {
    cu8: Vec<Cu8>,
    cs16: Vec<Cs16>,
    cf32: Vec<Cf32>,
}

impl Buffers {
    fn new(len: usize) -> Self {
        Self {
            cu8: vec![Cu8::default(); len],
            cs16: vec![Cs16::default(); len],
            cf32: vec![Cf32::default(); len],
        }
    }

    fn get(&mut self, format: SampleFormat, len: usize) -> SampleBuffer<'_> {
        match format {
            SampleFormat::Cu8 => SampleBuffer::from(&mut self.cu8[..len]),
            SampleFormat::Cs16 => SampleBuffer::from(&mut self.cs16[..len]),
            SampleFormat::Cf32 => SampleBuffer::from(&mut self.cf32[..len]),
        }
    }
}

fn lowest(scale: &GainScale) -> Option<GainLevel> {
    match scale {
        GainScale::Decibels(set) => set.min().map(GainLevel::Decibels),
        GainScale::Index { .. } => Some(GainLevel::Index(0)),
    }
}

fn highest(scale: &GainScale) -> Option<GainLevel> {
    match scale {
        GainScale::Decibels(set) => set.max().map(GainLevel::Decibels),
        GainScale::Index { max } => Some(GainLevel::Index(*max)),
    }
}

/// Settings inside the declared limits: lowest frequency, rate and gain, preferred format.
fn baseline(caps: &Capabilities) -> Option<DeviceSettings> {
    let gain = if let Some(overall) = &caps.gain.overall {
        GainMode::Overall(overall.min()?)
    } else if !caps.gain.stages.is_empty() {
        GainMode::Stages(
            caps.gain
                .stages
                .iter()
                .map(|s| {
                    lowest(&s.scale).map(|level| StageGain {
                        stage: s.name.clone(),
                        level,
                    })
                })
                .collect::<Option<_>>()?,
        )
    } else if let Some(preset) = caps.gain.presets.first() {
        GainMode::Preset {
            name: preset.name.clone(),
            index: 0,
        }
    } else {
        GainMode::Stages(Vec::new())
    };
    Some(DeviceSettings {
        frequency: caps.frequencies.min()?,
        sample_rate: caps.sample_rates.min()?,
        bandwidth: None,
        gain,
        agc: AgcSetting::Off,
        bias_tee: false,
        format: caps.formats.first()?.format,
        device_settings: Vec::new(),
    })
}

/// Lowest and highest value of a set, without repetition.
fn extremes<T: Copy + PartialEq>(min: Option<T>, max: Option<T>) -> Vec<T> {
    let mut values: Vec<T> = min.into_iter().collect();
    if let Some(max) = max
        && !values.contains(&max)
    {
        values.push(max);
    }
    values
}

/// Up to six listed rates, or the extremes of the ranges.
fn rate_candidates(set: &ValueSet<SamplesPerSecond>) -> Vec<SamplesPerSecond> {
    match set {
        ValueSet::List(values) => values.iter().copied().take(6).collect(),
        ValueSet::Ranges(_) => extremes(set.min(), set.max()),
    }
}

/// A value the set does not accept, if one is easy to find.
fn outside<T: crate::contract::RangeValue>(
    set: &ValueSet<T>,
    candidates: impl IntoIterator<Item = T>,
) -> Option<T> {
    candidates.into_iter().find(|v| !set.contains(*v))
}

fn invalid_rate(set: &ValueSet<SamplesPerSecond>) -> Option<SamplesPerSecond> {
    let max = set.max().map_or(0, |m| m.0);
    let min = set.min().map_or(0, |m| m.0);
    outside(
        set,
        [
            SamplesPerSecond(max.saturating_add(1)),
            SamplesPerSecond(min.saturating_sub(1)),
            SamplesPerSecond(0),
        ],
    )
}

fn invalid_frequency(set: &ValueSet<Hertz>) -> Option<Hertz> {
    let max = set.max().map_or(0, |m| m.0);
    let min = set.min().map_or(0, |m| m.0);
    outside(
        set,
        [
            Hertz(max.saturating_add(1)),
            Hertz(min.saturating_sub(1)),
            Hertz(0),
        ],
    )
}

fn other_format(format: SampleFormat) -> SampleFormat {
    if format == SampleFormat::Cf32 {
        SampleFormat::Cu8
    } else {
        SampleFormat::Cf32
    }
}

impl Suite<'_> {
    fn violation(&mut self, check: &'static str, detail: impl Into<String>) {
        self.report.checks += 1;
        self.report.violations.push(Violation {
            check,
            detail: detail.into(),
        });
    }

    fn expect(&mut self, check: &'static str, ok: bool, detail: impl FnOnce() -> String) {
        self.report.checks += 1;
        if !ok {
            self.report.violations.push(Violation {
                check,
                detail: detail(),
            });
        }
    }

    /// A call that must not succeed.
    fn refused<T: fmt::Debug>(
        &mut self,
        check: &'static str,
        what: &str,
        result: &Result<T, SdrHalError>,
    ) {
        self.expect(check, result.is_err(), || {
            format!("{what} succeeded: {result:?}")
        });
    }

    fn open(&mut self, check: &'static str) -> Option<Box<dyn Device>> {
        match self.target.connect() {
            Ok(device) => {
                self.report.checks += 1;
                Some(device)
            }
            Err(error) => {
                self.violation(check, format!("connect failed: {error:?}"));
                None
            }
        }
    }

    /// Opens and applies the settings; `None` (with a violation) when that fails.
    fn open_configured(
        &mut self,
        check: &'static str,
        settings: &DeviceSettings,
    ) -> Option<Box<dyn Device>> {
        let mut device = self.open(check)?;
        match device.configure(settings) {
            Ok(_) => Some(device),
            Err(error) => {
                self.violation(
                    check,
                    format!("configure with valid settings failed: {error:?}"),
                );
                None
            }
        }
    }

    fn discovery(&mut self) {
        let found = match self.target.entry_point.discover() {
            Ok(found) => found,
            Err(error) => return self.violation("discovery", format!("failed: {error:?}")),
        };
        if self.target.remote.is_some() {
            // Remote sources are configured, never discovered (ADR-034 decision 3).
            self.expect("discovery", found.is_empty(), || {
                format!("a remote driver discovered {found:?}")
            });
            let by_descriptor = self
                .target
                .entry_point
                .connect(&self.target.unit)
                .map(|_| ());
            self.expect(
                "discovery",
                matches!(by_descriptor, Err(SdrHalError::DeviceNotFound)),
                || format!("Connect by descriptor of a remote source gave {by_descriptor:?}"),
            );
            return;
        }
        let unit = &self.target.unit;
        self.expect(
            "discovery",
            found
                .iter()
                .any(|d| d.driver == unit.driver && d.path == unit.path),
            || format!("the unit {} is not reported", unit.path),
        );
        let mut paths = BTreeSet::new();
        for d in found.iter().filter(|d| d.driver == unit.driver) {
            let path = d.path.clone();
            self.expect(
                "descriptor",
                !d.manufacturer.trim().is_empty()
                    && !d.model.trim().is_empty()
                    && !d.path.trim().is_empty()
                    && d.serial.as_ref().is_none_or(|s| !s.trim().is_empty()),
                || format!("incomplete descriptor {d:?}"),
            );
            self.expect("descriptor", paths.insert(path), || {
                format!("path {} reported twice", d.path)
            });
            if d.simulated {
                let text = format!("{} {}", d.manufacturer, d.model).to_lowercase();
                self.expect("descriptor", text.contains("simulated"), || {
                    format!("simulated unit not identified as such in its texts: {d:?}")
                });
            }
        }
        self.expect(
            "descriptor",
            found.iter().all(|d| d.driver == unit.driver),
            || "Discovery reports units of another driver".to_owned(),
        );
    }

    fn check_capabilities(&mut self, caps: &Capabilities) {
        let problems = check_capabilities(caps);
        self.expect("capabilities", problems.is_empty(), || problems.join(", "));
    }

    fn check_fresh_status(&mut self, device: &dyn Device) {
        let caps = device.capabilities();
        let status = device.status();
        self.expect(
            "status",
            status.connection == ConnectionState::Connected,
            || format!("a new device is {:?}", status.connection),
        );
        self.expect("status", status.stream == StreamState::Stopped, || {
            "a new device is streaming".to_owned()
        });
        self.expect("status", status.applied.is_none(), || {
            "a new device reports applied settings before Configure".to_owned()
        });
        self.expect(
            "capability_revision",
            status.capabilities_revision == caps.revision,
            || {
                format!(
                    "status revision {} differs from capabilities revision {}",
                    status.capabilities_revision, caps.revision
                )
            },
        );
        self.expect(
            "status",
            !status.sample_loss.is_empty()
                && status.sample_loss.iter().all(|c| {
                    c.origin != LossOrigin::NotObservable
                        || (c.events.is_none() && c.samples.is_none())
                }),
            || format!("inconsistent sample loss counters {:?}", status.sample_loss),
        );
        self.expect(
            "unsupported_feature",
            status.bias_tee.is_some() == caps.has_bias_tee(),
            || format!("Bias-T state {:?} against its capability", status.bias_tee),
        );
        self.expect(
            "unsupported_feature",
            caps.temperature_sensor || status.temperature.is_none(),
            || "a temperature is reported without a sensor".to_owned(),
        );
    }

    fn open_and_close(&mut self) {
        let Some(mut device) = self.open("connect") else {
            return;
        };
        let unit = &self.target.unit;
        self.expect(
            "connect",
            device.descriptor().path == unit.path && device.descriptor().driver == unit.driver,
            || format!("the device reports descriptor {:?}", device.descriptor()),
        );
        let caps = device.capabilities().clone();
        self.check_capabilities(&caps);
        self.expect(
            "capability_revision",
            device.capabilities() == &caps,
            || "the capabilities changed without any operation".to_owned(),
        );
        self.check_fresh_status(device.as_ref());

        let first = device.disconnect();
        let second = device.disconnect();
        self.expect("disconnect", first.is_ok() && second.is_ok(), || {
            format!("disconnect is not idempotent: {first:?}, {second:?}")
        });
        let status = device.status();
        self.expect(
            "disconnect",
            status.connection == ConnectionState::Closed,
            || format!("after disconnect the device is {:?}", status.connection),
        );
        if let Some(base) = baseline(&caps) {
            let result = device.configure(&base);
            self.refused("disconnect", "configure after disconnect", &result);
        }
        let result = device.start_stream().map(|_| ());
        self.refused("disconnect", "start_stream after disconnect", &result);
        drop(device);

        // Dropping the device (closed or not) allows reopening it.
        if let Some(device) = self.open("drop") {
            drop(device);
            if let Some(again) = self.open("drop") {
                drop(again);
            }
        }
    }

    fn exclusive_open(&mut self) {
        if !self.target.exclusive_open_testable {
            return;
        }
        let Some(first) = self.open("exclusive_open") else {
            return;
        };
        let second = self.target.connect();
        self.expect(
            "exclusive_open",
            matches!(second, Err(SdrHalError::DeviceBusy)),
            || match &second {
                Ok(_) => "a second connect of an open unit succeeded".to_owned(),
                Err(e) => format!("a second connect failed with {e:?} instead of device_busy"),
            },
        );
        drop(second);
        drop(first);
        if let Some(device) = self.open("exclusive_open") {
            drop(device);
        }
    }

    fn unconfigured(&mut self) {
        let Some(mut device) = self.open("unconfigured") else {
            return;
        };
        let result = device.start_stream().map(|_| ());
        self.expect(
            "unconfigured",
            matches!(result, Err(SdrHalError::InvalidState { .. })),
            || format!("start_stream before configure gave {result:?}"),
        );
    }

    fn configure(&mut self, base: &DeviceSettings) {
        let Some(mut device) = self.open("configure") else {
            return;
        };
        let caps = device.capabilities().clone();
        match device.configure(base) {
            Ok(applied) => {
                let status = device.status();
                self.expect(
                    "configure",
                    applied.format == base.format
                        && caps.frequencies.contains(applied.frequency)
                        && device
                            .capabilities()
                            .sample_rates
                            .contains(applied.sample_rate),
                    || format!("applied settings outside the request or the limits: {applied:?}"),
                );
                self.expect(
                    "configure",
                    status.applied.as_ref() == Some(&applied),
                    || {
                        format!(
                            "status {:?} differs from applied {applied:?}",
                            status.applied
                        )
                    },
                );
            }
            Err(error) => {
                return self.violation("configure", format!("baseline refused: {error:?}"));
            }
        }
        for format in caps.formats.iter().map(|f| f.format) {
            let settings = DeviceSettings {
                format,
                ..base.clone()
            };
            let result = device.configure(&settings);
            self.expect(
                "configure",
                result.as_ref().is_ok_and(|a| a.format == format),
                || format!("configure in declared format {format} gave {result:?}"),
            );
        }
        let defaults = DeviceSettings {
            device_settings: caps
                .device_settings
                .iter()
                .map(|d| DeviceSetting {
                    key: d.key.clone(),
                    value: d.default.clone(),
                })
                .collect(),
            ..base.clone()
        };
        let result = device.configure(&defaults);
        self.expect("device_settings", result.is_ok(), || {
            format!("configure with every default device setting gave {result:?}")
        });

        self.configure_atomic(device.as_mut(), base);
    }

    /// All or nothing: one invalid value among valid changes leaves everything as it was.
    fn configure_atomic(&mut self, device: &mut dyn Device, base: &DeviceSettings) {
        let _ = device.configure(base);
        let before = device.status().applied;
        let caps = device.capabilities().clone();
        if let Some(rate) = invalid_rate(&caps.sample_rates) {
            let bad = DeviceSettings {
                frequency: caps.frequencies.max().unwrap_or(base.frequency),
                sample_rate: rate,
                ..base.clone()
            };
            let result = device.configure(&bad);
            self.refused(
                "configure_atomic",
                "configure with an invalid sample rate",
                &result,
            );
            let after = device.status().applied;
            self.expect("configure_atomic", after == before, || {
                format!("a refused configure changed the settings to {after:?}")
            });
        }
        if let Some(frequency) = invalid_frequency(&caps.frequencies) {
            let gain = caps
                .gain
                .stages
                .iter()
                .map(|s| {
                    highest(&s.scale).map(|level| StageGain {
                        stage: s.name.clone(),
                        level,
                    })
                })
                .collect::<Option<Vec<_>>>()
                .filter(|s| !s.is_empty())
                .map_or_else(|| base.gain.clone(), GainMode::Stages);
            let bad = DeviceSettings {
                frequency,
                gain,
                ..base.clone()
            };
            let result = device.configure(&bad);
            self.refused(
                "configure_atomic",
                "configure with an invalid frequency",
                &result,
            );
            let after = device.status().applied;
            self.expect("configure_atomic", after == before, || {
                format!("a refused configure changed the settings to {after:?}")
            });
        }
    }

    /// The applied settings and the revision consistency after an operation.
    fn after_set(&mut self, check: &'static str, device: &dyn Device, last_revision: &mut u32) {
        let status = device.status();
        let revision = device.capabilities().revision;
        self.expect(
            "capability_revision",
            status.capabilities_revision == revision && revision >= *last_revision,
            || {
                format!(
                    "{check}: revision {revision} (status {}, previous {last_revision})",
                    status.capabilities_revision
                )
            },
        );
        *last_revision = revision;
        self.expect(check, status.applied.is_some(), || {
            "no applied settings after a successful setter".to_owned()
        });
    }

    #[allow(clippy::too_many_lines)] // one block per setter, read in sequence
    fn setters(&mut self, base: &DeviceSettings) {
        let Some(mut device) = self.open_configured("configure", base) else {
            return;
        };
        let mut revision = device.capabilities().revision;
        let caps = device.capabilities().clone();

        for frequency in extremes(caps.frequencies.min(), caps.frequencies.max()) {
            let result = device.set_frequency(frequency);
            let applied = device.status().applied.map(|a| a.frequency);
            self.expect(
                "set_frequency",
                result
                    .as_ref()
                    .is_ok_and(|f| caps.frequencies.contains(*f) && applied == Some(*f)),
                || format!("set_frequency({frequency}) gave {result:?}, status {applied:?}"),
            );
            self.after_set("set_frequency", device.as_ref(), &mut revision);
        }

        for rate in rate_candidates(&caps.sample_rates) {
            let result = device.set_sample_rate(rate);
            let applied = device.status().applied.map(|a| a.sample_rate);
            self.expect(
                "set_sample_rate",
                result.as_ref().is_ok_and(|r| {
                    device.capabilities().sample_rates.contains(*r) && applied == Some(*r)
                }),
                || format!("set_sample_rate({rate}) gave {result:?}, status {applied:?}"),
            );
            self.after_set("set_sample_rate", device.as_ref(), &mut revision);
        }
        let _ = device.set_sample_rate(base.sample_rate);
        self.after_set("set_sample_rate", device.as_ref(), &mut revision);

        if let Some(bandwidths) = device.capabilities().bandwidths.clone() {
            for bandwidth in extremes(bandwidths.min(), bandwidths.max()) {
                let result = device.set_bandwidth(Some(bandwidth));
                let applied = device.status().applied.map(|a| a.bandwidth);
                self.expect(
                    "set_bandwidth",
                    result.as_ref().is_ok_and(|b| {
                        b.is_none_or(|b| bandwidths.contains(b)) && applied == Some(*b)
                    }),
                    || format!("set_bandwidth({bandwidth}) gave {result:?}, status {applied:?}"),
                );
                self.after_set("set_bandwidth", device.as_ref(), &mut revision);
            }
            let result = device.set_bandwidth(None);
            self.expect("set_bandwidth", result.is_ok(), || {
                format!("set_bandwidth(None) gave {result:?}")
            });
        }

        let mut gains = Vec::new();
        if let Some(overall) = &caps.gain.overall {
            for db in extremes(overall.min(), overall.max()) {
                gains.push(GainMode::Overall(db));
            }
        }
        for stage in &caps.gain.stages {
            for level in [lowest(&stage.scale), highest(&stage.scale)]
                .into_iter()
                .flatten()
            {
                gains.push(GainMode::Stages(vec![StageGain {
                    stage: stage.name.clone(),
                    level,
                }]));
            }
        }
        for preset in &caps.gain.presets {
            for index in [0, preset.max_index] {
                gains.push(GainMode::Preset {
                    name: preset.name.clone(),
                    index,
                });
            }
        }
        let all_stages: BTreeSet<_> = caps.gain.stages.iter().map(|s| s.name.as_str()).collect();
        for gain in gains {
            let result = device.set_gain(&gain);
            let applied = device.status().applied.map(|a| a.gain);
            let complete = match &result {
                Ok(GainMode::Stages(stages)) => {
                    stages
                        .iter()
                        .map(|s| s.stage.as_str())
                        .collect::<BTreeSet<_>>()
                        == all_stages
                }
                Ok(_) => true,
                Err(_) => false,
            };
            self.expect(
                "set_gain",
                complete && result.as_ref().ok() == applied.as_ref(),
                || format!("set_gain({gain:?}) gave {result:?}, status {applied:?}"),
            );
            self.after_set("set_gain", device.as_ref(), &mut revision);
        }

        let modes = caps
            .agc_modes
            .iter()
            .map(|m| AgcSetting::Mode(m.clone()))
            .chain([AgcSetting::Off]);
        for agc in modes {
            let result = device.set_agc(&agc);
            let applied = device.status().applied.map(|a| a.agc);
            self.expect(
                "set_agc",
                result.as_ref().is_ok_and(|a| a == &agc) && applied.as_ref() == Some(&agc),
                || format!("set_agc({agc:?}) gave {result:?}, status {applied:?}"),
            );
            self.after_set("set_agc", device.as_ref(), &mut revision);
        }

        if caps.has_bias_tee() {
            for enabled in [true, false] {
                let result = device.set_bias_tee(enabled);
                let status = device.status();
                self.expect(
                    "set_bias_tee",
                    result == Ok(enabled)
                        && status.bias_tee.is_some_and(|b| b.enabled == enabled)
                        && status
                            .applied
                            .as_ref()
                            .is_some_and(|a| a.bias_tee == enabled),
                    || format!("set_bias_tee({enabled}) gave {result:?}, status {status:?}"),
                );
                self.after_set("set_bias_tee", device.as_ref(), &mut revision);
            }
        }

        let first = device.capabilities().clone();
        let _ = device.status();
        self.expect(
            "capability_revision",
            device.capabilities() == &first,
            || "the capabilities changed while only reading the status".to_owned(),
        );
    }

    fn unsupported_features(&mut self, base: &DeviceSettings) {
        let Some(mut device) = self.open_configured("unsupported_feature", base) else {
            return;
        };
        let caps = device.capabilities().clone();
        let before = device.status().applied;
        let check = "unsupported_feature";
        if caps.bandwidths.is_none() {
            let result = device.set_bandwidth(Some(Hertz(1_000_000)));
            self.refused(check, "set_bandwidth without bandwidth support", &result);
            let settings = DeviceSettings {
                bandwidth: Some(Hertz(1_000_000)),
                ..base.clone()
            };
            let result = device.configure(&settings);
            self.refused(check, "configure with a bandwidth without support", &result);
        }
        if caps.gain.overall.is_none() {
            let result = device.set_gain(&GainMode::Overall(crate::contract::Decibels(0.0)));
            self.refused(check, "overall gain without an overall range", &result);
        }
        if caps.gain.stages.is_empty() {
            let result = device.set_gain(&GainMode::Stages(vec![StageGain {
                stage: "absent_stage".into(),
                level: GainLevel::Index(0),
            }]));
            self.refused(check, "a gain stage without stages", &result);
        }
        if caps.gain.presets.is_empty() {
            let result = device.set_gain(&GainMode::Preset {
                name: "absent_preset".into(),
                index: 0,
            });
            self.refused(check, "a gain preset without presets", &result);
        }
        if caps.agc_modes.is_empty() {
            let result = device.set_agc(&AgcSetting::Mode("auto".into()));
            self.refused(check, "an AGC mode without AGC", &result);
        }
        if !caps.has_bias_tee() {
            for enabled in [true, false] {
                let result = device.set_bias_tee(enabled);
                self.refused(check, "set_bias_tee without Bias-T", &result);
            }
            let settings = DeviceSettings {
                bias_tee: true,
                ..base.clone()
            };
            let result = device.configure(&settings);
            self.refused(
                check,
                "configure with the Bias-T on without Bias-T",
                &result,
            );
            let status = device.status();
            self.expect(check, status.bias_tee.is_none(), || {
                format!(
                    "a Bias-T state is reported without Bias-T: {:?}",
                    status.bias_tee
                )
            });
        }
        for format in [SampleFormat::Cu8, SampleFormat::Cs16, SampleFormat::Cf32] {
            if !caps.supports_format(format) {
                let settings = DeviceSettings {
                    format,
                    ..base.clone()
                };
                let result = device.configure(&settings);
                self.refused(check, "configure in an undeclared format", &result);
            }
        }
        let after = device.status().applied;
        self.expect(check, after == before, || {
            format!("refused commands changed the settings from {before:?} to {after:?}")
        });
    }

    /// The negative cases generated from the declared capabilities: each is refused with the
    /// expected kind (an out-of-range error names its setting), and none changes the settings.
    fn rejections(&mut self, base: &DeviceSettings) {
        let check = "rejection";
        let Some(mut device) = self.open_configured(check, base) else {
            return;
        };
        let caps = device.capabilities().clone();
        let before = device.status().applied;
        for case in negative_cases(&caps, base) {
            let result = match &case.command {
                CaseCommand::Configure(s) => device.configure(s).map(|_| ()),
                CaseCommand::Frequency(f) => device.set_frequency(*f).map(|_| ()),
                CaseCommand::SampleRate(r) => device.set_sample_rate(*r).map(|_| ()),
                CaseCommand::Bandwidth(b) => device.set_bandwidth(*b).map(|_| ()),
                CaseCommand::Gain(g) => device.set_gain(g).map(|_| ()),
                CaseCommand::Agc(a) => device.set_agc(a).map(|_| ()),
                CaseCommand::BiasTee(b) => device.set_bias_tee(*b).map(|_| ()),
            };
            let ok = match (&result, case.expected) {
                (Err(SdrHalError::OutOfRange { setting, .. }), Expected::OutOfRange) => {
                    !setting.is_empty()
                }
                (Err(SdrHalError::Unsupported { .. }), Expected::Unsupported) => true,
                _ => false,
            };
            self.expect(check, ok, || {
                format!(
                    "{}: expected {:?}, got {result:?}",
                    case.what, case.expected
                )
            });
        }
        let after = device.status().applied;
        self.expect(check, after == before, || {
            format!("refused commands changed the settings from {before:?} to {after:?}")
        });
    }

    /// Reads `reads_per_stream` blocks and checks counts, timing and sequence. Returns whether
    /// the stream delivered them.
    fn read_blocks(
        &mut self,
        reader: &mut dyn StreamReader,
        buffers: &mut Buffers,
        format: SampleFormat,
    ) -> bool {
        let len = self.target.block_samples.max(1);
        let timeout = self.target.read_timeout;
        let mut expected = 0_u64;
        let mut timeouts = 0;
        while expected < self.target.reads_per_stream as u64 {
            let started = Instant::now();
            let result = reader.read(buffers.get(format, len), timeout);
            let elapsed = started.elapsed();
            self.expect(
                "read_timeout",
                elapsed <= timeout + TIMEOUT_TOLERANCE,
                || format!("a read with timeout {timeout:?} took {elapsed:?}"),
            );
            match result {
                Ok(info) => {
                    self.expect("read_samples", (1..=len).contains(&info.samples), || {
                        format!("{} samples written into a buffer of {len}", info.samples)
                    });
                    self.expect("sequence", info.sequence == expected, || {
                        format!("sequence {} where {expected} was expected", info.sequence)
                    });
                    expected += 1;
                }
                Err(StreamError::Timeout) if timeouts < self.target.reads_per_stream => {
                    timeouts += 1;
                }
                Err(error) => {
                    self.violation("read_samples", format!("read failed: {error:?}"));
                    return false;
                }
            }
        }
        true
    }

    fn streaming_changes(&mut self, device: &mut dyn Device, base: &DeviceSettings) {
        let caps = device.capabilities().clone();
        let allowed = caps.streaming_changes;
        let check = "streaming_changes";
        let frequency = device.set_frequency(base.frequency);
        if allowed.frequency {
            self.expect(check, frequency.is_ok(), || {
                format!("frequency declared changeable while streaming: {frequency:?}")
            });
        } else {
            self.refused(check, "set_frequency while streaming", &frequency);
        }
        if !allowed.sample_rate {
            let result = device.set_sample_rate(base.sample_rate);
            self.refused(check, "set_sample_rate while streaming", &result);
        }
        let gain = device.set_gain(&base.gain);
        if allowed.gain {
            self.expect(check, gain.is_ok(), || {
                format!("gain declared changeable while streaming: {gain:?}")
            });
        } else {
            self.refused(check, "set_gain while streaming", &gain);
        }
        if caps.has_bias_tee() && !allowed.bias_tee {
            let result = device.set_bias_tee(false);
            self.refused(check, "set_bias_tee while streaming", &result);
        }
        let configure = device.configure(base);
        self.refused(check, "configure while streaming", &configure);
        self.expect(
            check,
            device.status().stream == StreamState::Streaming,
            || "a refused change stopped the stream".to_owned(),
        );
    }

    fn stream(&mut self, base: &DeviceSettings, format: SampleFormat, full: bool) {
        let settings = DeviceSettings {
            format,
            ..base.clone()
        };
        let Some(mut device) = self.open_configured("stream_lifecycle", &settings) else {
            return;
        };
        let mut buffers = Buffers::new(self.target.block_samples.max(1));
        let mut reader = match device.start_stream() {
            Ok(reader) => reader,
            Err(error) => {
                return self.violation("stream_lifecycle", format!("start_stream: {error:?}"));
            }
        };
        self.expect("stream_lifecycle", reader.format() == format, || {
            format!(
                "the reader delivers {} for a {format} stream",
                reader.format()
            )
        });
        self.expect(
            "stream_lifecycle",
            device.status().stream == StreamState::Streaming,
            || "the status is not streaming after start_stream".to_owned(),
        );
        let second = device.start_stream().map(|_| ());
        self.refused("stream_lifecycle", "a second start_stream", &second);

        let wrong = other_format(format);
        let result = reader.read(buffers.get(wrong, 1), self.target.read_timeout);
        self.expect(
            "read_samples",
            result
                == Err(StreamError::FormatMismatch {
                    expected: format,
                    found: wrong,
                }),
            || format!("a {wrong} buffer on a {format} stream gave {result:?}"),
        );
        let result = reader.read(buffers.get(format, 0), self.target.read_timeout);
        self.expect(
            "read_samples",
            result == Err(StreamError::EmptyBuffer),
            || format!("an empty buffer gave {result:?}"),
        );

        if !self.read_blocks(reader.as_mut(), &mut buffers, format) {
            return;
        }
        if full {
            self.streaming_changes(device.as_mut(), &settings);
        }

        let stop = device.stop_stream();
        self.expect("stop_stream", stop.is_ok(), || {
            format!("stop_stream: {stop:?}")
        });
        self.expect(
            "stop_stream",
            device.status().stream == StreamState::Stopped,
            || "the status is still streaming after stop_stream".to_owned(),
        );
        let result = reader.read(buffers.get(format, 1), self.target.read_timeout);
        self.expect("stop_stream", result == Err(StreamError::Stopped), || {
            format!("a read after stop_stream gave {result:?}")
        });
        let again = device.stop_stream();
        self.expect("stop_stream", again.is_ok(), || {
            format!("a second stop_stream: {again:?}")
        });
        drop(reader);

        // Restart: a new reader starts its sequence at 0; dropping it stops the stream.
        match device.start_stream() {
            Ok(mut reader) => {
                let result = loop {
                    match reader.read(buffers.get(format, 1), self.target.read_timeout) {
                        Err(StreamError::Timeout) => {}
                        other => break other,
                    }
                };
                self.expect(
                    "sequence",
                    result.as_ref().is_ok_and(|i| i.sequence == 0),
                    || format!("the first read after a restart gave {result:?}"),
                );
                drop(reader);
                self.expect(
                    "drop",
                    device.status().stream == StreamState::Stopped,
                    || "dropping the reader did not stop the stream".to_owned(),
                );
            }
            Err(error) => self.violation("stream_lifecycle", format!("restart: {error:?}")),
        }
    }

    fn stream_end_on_disconnect(&mut self, base: &DeviceSettings) {
        let read_timeout = self.target.read_timeout;
        // Disconnect while streaming ends the stream.
        if let Some(mut device) = self.open_configured("stream_lifecycle", base) {
            match device.start_stream() {
                Ok(mut reader) => {
                    let result = device.disconnect();
                    self.expect("disconnect", result.is_ok(), || {
                        format!("disconnect while streaming: {result:?}")
                    });
                    let mut buffers = Buffers::new(1);
                    let read = reader.read(buffers.get(base.format, 1), read_timeout);
                    self.expect("disconnect", read == Err(StreamError::Stopped), || {
                        format!("a read after disconnect gave {read:?}")
                    });
                }
                Err(error) => self.violation("stream_lifecycle", format!("start: {error:?}")),
            }
        }
        // Dropping the device ends the stream and frees the unit.
        if let Some(mut device) = self.open_configured("drop", base) {
            match device.start_stream() {
                Ok(mut reader) => {
                    drop(device);
                    let mut buffers = Buffers::new(1);
                    let read = reader.read(buffers.get(base.format, 1), read_timeout);
                    self.expect("drop", read == Err(StreamError::Stopped), || {
                        format!("a read after dropping the device gave {read:?}")
                    });
                    drop(reader);
                    if let Some(device) = self.open("drop") {
                        drop(device);
                    }
                }
                Err(error) => self.violation("stream_lifecycle", format!("start: {error:?}")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::{Decibels, ValueRange};

    #[test]
    fn invalid_values_are_found_outside_the_sets() {
        let rates = ValueSet::List(vec![SamplesPerSecond(1_000), SamplesPerSecond(2_000)]);
        assert_eq!(invalid_rate(&rates), Some(SamplesPerSecond(2_001)));
        let frequencies = ValueSet::Ranges(vec![ValueRange::continuous(Hertz(0), Hertz(u64::MAX))]);
        assert_eq!(invalid_frequency(&frequencies), None);
    }

    #[test]
    fn extremes_do_not_repeat() {
        assert_eq!(extremes(Some(1), Some(1)), [1]);
        assert_eq!(extremes(Some(1), Some(2)), [1, 2]);
        assert_eq!(extremes::<u8>(None, None), Vec::<u8>::new());
    }

    #[test]
    fn gain_levels_follow_the_scale() {
        let db = GainScale::Decibels(ValueSet::List(vec![Decibels(3.0), Decibels(9.0)]));
        assert_eq!(lowest(&db), Some(GainLevel::Decibels(Decibels(3.0))));
        assert_eq!(highest(&db), Some(GainLevel::Decibels(Decibels(9.0))));
        let index = GainScale::Index { max: 7 };
        assert_eq!(lowest(&index), Some(GainLevel::Index(0)));
        assert_eq!(highest(&index), Some(GainLevel::Index(7)));
    }

    #[test]
    fn an_empty_report_has_not_passed() {
        assert!(!ContractReport::default().passed());
    }
}
