// SPDX-License-Identifier: GPL-3.0-or-later

//! The campaign runner: the steps, in order, against one unit.

use std::process::Command;
use std::time::{Duration, Instant};

use crate::contract::{
    AgcSetting, Capabilities, Cf32, Cs16, Cu8, Device, DeviceDescriptor, DeviceSetting,
    DeviceSettings, DeviceStatus, DriverEntryPoint, GainMode, Hertz, LossOrigin, SampleBuffer,
    SampleFormat, SamplesPerSecond, SettingKind, SettingValue, StreamError, StreamReader, ValueSet,
};
use crate::error::SdrHalError;

use super::host::{HostInfo, cpu_times, utc_now};
use super::report::{
    CampaignReport, CapabilitySummary, ContractSummary, Outcome, RoundTrip, Step, StreamRun,
};
use crate::testing::{ContractTarget, run_contract_suite};

/// Sample rates tried besides the ends of the declared ranges, when the unit accepts them.
const COMMON_RATES: [u64; 9] = [
    250_000, 1_024_000, 2_048_000, 2_400_000, 2_560_000, 2_880_000, 3_000_000, 6_000_000,
    10_000_000,
];

/// Shell commands that unplug and replug the unit without a hand (on Linux, writing `0` then `1`
/// to the `authorized` file of the unit in sysfs does both).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnplugHooks {
    /// Makes the unit disappear from the bus.
    pub unplug: String,
    /// Brings it back.
    pub replug: String,
}

/// What to run and how long.
#[derive(Clone, Debug)]
pub struct CampaignConfig {
    /// Center frequency of the streaming runs; moved into the unit's range when outside it.
    pub center: Hertz,
    /// Duration of each streaming run.
    pub run: Duration,
    /// The sample rates to stream; `None` takes them from the capabilities (every listed rate, the
    /// ends of every range and the common rates the unit accepts).
    pub rates: Option<Vec<u64>>,
    /// Run the contract suite first (it switches the Bias-T when the unit has one).
    pub contract_suite: bool,
    /// Allow the Bias-T to be switched on. Off by default: only for an antenna port that is open or
    /// meant to be powered.
    pub bias_tee: bool,
    /// Turn on the test mode of a unit that has one (the RTL2832U counter), which makes loss the
    /// library cannot report measurable.
    pub test_counter: bool,
    /// Connect and disconnect cycles.
    pub cycles: u32,
    /// Commands that unplug and replug the unit; without them the step is not run.
    pub unplug: Option<UnplugHooks>,
    /// The machine.
    pub host: HostInfo,
    /// Library version, as the operator declares it.
    pub library: Option<String>,
    /// Firmware, as the operator declares it.
    pub firmware: Option<String>,
    /// Notes recorded in the result (antenna state, other load).
    pub notes: Vec<String>,
}

impl CampaignConfig {
    /// The defaults: 10 s per run at 137.1 MHz, the rates of the capabilities, the contract suite,
    /// 5 cycles, Bias-T off, no unplug commands.
    #[must_use]
    pub fn new(host: HostInfo) -> Self {
        Self {
            center: Hertz(137_100_000),
            run: Duration::from_secs(10),
            rates: None,
            contract_suite: true,
            bias_tee: false,
            test_counter: true,
            cycles: 5,
            unplug: None,
            host,
            library: None,
            firmware: None,
            notes: Vec::new(),
        }
    }
}

fn mask(serial: &str) -> String {
    let tail: String = serial
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("****{tail}")
}

fn started_stamp() -> String {
    let (y, mo, d, h, mi, s) = utc_now();
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

fn describe_set<T: crate::contract::RangeValue>(
    set: &ValueSet<T>,
    show: impl Fn(T) -> String,
) -> String {
    match set {
        ValueSet::List(values) => values
            .iter()
            .map(|v| show(*v))
            .collect::<Vec<_>>()
            .join(", "),
        ValueSet::Ranges(ranges) => ranges
            .iter()
            .map(|r| format!("{} to {}", show(r.min), show(r.max)))
            .collect::<Vec<_>>()
            .join("; "),
    }
}

fn summarize(caps: &Capabilities) -> CapabilitySummary {
    let gain = {
        let mut parts = Vec::new();
        if let Some(overall) = &caps.gain.overall {
            parts.push(format!(
                "overall {} dB",
                describe_set(overall, |v| format!("{}", v.0))
            ));
        }
        if !caps.gain.stages.is_empty() {
            let names: Vec<_> = caps.gain.stages.iter().map(|s| s.name.as_str()).collect();
            parts.push(format!("stages {}", names.join(", ")));
        }
        if !caps.gain.presets.is_empty() {
            let presets: Vec<_> = caps
                .gain
                .presets
                .iter()
                .map(|p| format!("{} 0..{}", p.name, p.max_index))
                .collect();
            parts.push(format!("presets {}", presets.join(", ")));
        }
        if parts.is_empty() {
            "none".to_owned()
        } else {
            parts.join("; ")
        }
    };
    CapabilitySummary {
        revision: caps.revision,
        frequencies: format!(
            "{} Hz",
            describe_set(&caps.frequencies, |v| v.0.to_string())
        ),
        sample_rates: format!(
            "{} S/s",
            describe_set(&caps.sample_rates, |v| v.0.to_string())
        ),
        formats: caps
            .formats
            .iter()
            .map(|f| match f.resolution_bits {
                Some(bits) => format!("{} ({bits} bit)", f.format),
                None => f.format.to_string(),
            })
            .collect(),
        gain,
        agc_modes: caps.agc_modes.clone(),
        bias_tee: format!("{:?}", caps.bias_tee),
        temperature_sensor: caps.temperature_sensor,
    }
}

/// The rates to stream.
fn rates_to_stream(config: &CampaignConfig, caps: &Capabilities) -> Vec<u64> {
    let mut rates: Vec<u64> = if let Some(rates) = &config.rates {
        rates.clone()
    } else {
        let mut found = match &caps.sample_rates {
            ValueSet::List(values) => values.iter().map(|v| v.0).collect(),
            ValueSet::Ranges(ranges) => ranges
                .iter()
                .flat_map(|r| [r.min.0, r.max.0])
                .collect::<Vec<_>>(),
        };
        found.extend(COMMON_RATES);
        found
    };
    rates.retain(|r| caps.sample_rates.contains(SamplesPerSecond(*r)));
    rates.sort_unstable();
    rates.dedup();
    rates
}

fn center_in_range(config: &CampaignConfig, caps: &Capabilities) -> Hertz {
    if caps.frequencies.contains(config.center) {
        config.center
    } else {
        caps.frequencies.min().unwrap_or(config.center)
    }
}

/// The gain every streaming run uses: the lowest of an overall table, else a preset at its
/// middle (the middle of the Airspy "linearity" preset, the one the station uses), else none.
fn streaming_gain(caps: &Capabilities) -> GainMode {
    if let Some(overall) = &caps.gain.overall
        && let Some(min) = overall.min()
    {
        return GainMode::Overall(min);
    }
    let preset = caps
        .gain
        .presets
        .iter()
        .find(|p| p.name == "linearity")
        .or_else(|| caps.gain.presets.first());
    match preset {
        Some(p) => GainMode::Preset {
            name: p.name.clone(),
            index: p.max_index / 2,
        },
        None => GainMode::Stages(Vec::new()),
    }
}

fn has_test_mode(caps: &Capabilities) -> bool {
    caps.device_setting("test_mode")
        .is_some_and(|d| matches!(d.kind, SettingKind::Bool))
}

fn settings_for(
    config: &CampaignConfig,
    caps: &Capabilities,
    rate: u64,
    format: SampleFormat,
) -> DeviceSettings {
    let test_mode = config.test_counter && has_test_mode(caps) && format == SampleFormat::Cu8;
    DeviceSettings {
        frequency: center_in_range(config, caps),
        sample_rate: SamplesPerSecond(rate),
        bandwidth: None,
        gain: streaming_gain(caps),
        agc: AgcSetting::Off,
        bias_tee: false,
        format,
        device_settings: if test_mode {
            vec![DeviceSetting {
                key: "test_mode".into(),
                value: SettingValue::Bool(true),
            }]
        } else {
            Vec::new()
        },
    }
}

fn loss_growth(before: &DeviceStatus, after: &DeviceStatus, origin: LossOrigin) -> Option<u64> {
    let value = |status: &DeviceStatus| {
        status
            .sample_loss
            .iter()
            .find(|c| c.origin == origin)
            .and_then(|c| c.events.or(c.samples))
    };
    Some(value(after)?.saturating_sub(value(before)?))
}

/// Buffers for each format the reader may deliver.
struct Buffers {
    cu8: Vec<Cu8>,
    cs16: Vec<Cs16>,
    cf32: Vec<Cf32>,
}

impl Buffers {
    fn new() -> Self {
        Self {
            cu8: vec![Cu8::default(); 65_536],
            cs16: vec![Cs16::default(); 65_536],
            cf32: vec![Cf32::default(); 65_536],
        }
    }

    fn buffer(&mut self, format: SampleFormat) -> SampleBuffer<'_> {
        match format {
            SampleFormat::Cu8 => SampleBuffer::from(&mut self.cu8[..]),
            SampleFormat::Cs16 => SampleBuffer::from(&mut self.cs16[..]),
            SampleFormat::Cf32 => SampleBuffer::from(&mut self.cf32[..]),
        }
    }
}

/// What the reading loop saw.
#[derive(Default)]
struct Reading {
    samples: u64,
    reported_lost: u64,
    discontinuities: u64,
    timeouts: u64,
    max_gap: Duration,
    counter_gaps: u64,
    error: Option<String>,
}

fn read_for(
    reader: &mut dyn StreamReader,
    buffers: &mut Buffers,
    duration: Duration,
    check_counter: bool,
) -> Reading {
    let mut reading = Reading::default();
    let mut previous: Option<u8> = None;
    let start = Instant::now();
    let mut last_ok = start;
    while start.elapsed() < duration {
        let format = reader.format();
        match reader.read(buffers.buffer(format), Duration::from_secs(1)) {
            Ok(info) => {
                let now = Instant::now();
                reading.max_gap = reading.max_gap.max(now - last_ok);
                last_ok = now;
                reading.samples += info.samples as u64;
                reading.reported_lost += info.samples_lost.unwrap_or(0);
                reading.discontinuities += u64::from(info.discontinuity);
                if check_counter {
                    for sample in &buffers.cu8[..info.samples.min(buffers.cu8.len())] {
                        for byte in [sample.i, sample.q] {
                            if previous.is_some_and(|p| p.wrapping_add(1) != byte) {
                                reading.counter_gaps += 1;
                            }
                            previous = Some(byte);
                        }
                    }
                }
            }
            Err(StreamError::Timeout) => reading.timeouts += 1,
            Err(error) => {
                reading.error = Some(error.to_string());
                break;
            }
        }
    }
    reading
}

/// One sustained run at one rate in one format. The device is left stopped.
fn stream_run(
    device: &mut dyn Device,
    config: &CampaignConfig,
    buffers: &mut Buffers,
    rate: u64,
    format: SampleFormat,
) -> StreamRun {
    let caps = device.capabilities().clone();
    let settings = settings_for(config, &caps, rate, format);
    let check_counter = !settings.device_settings.is_empty();
    let mut run = StreamRun {
        format: format.to_string(),
        requested_rate: rate,
        applied_rate: 0,
        seconds: 0.0,
        samples: 0,
        nominal: 0,
        reported_lost: 0,
        library_loss_events: None,
        driver_loss_events: None,
        discontinuities: 0,
        timeouts: 0,
        max_gap_ms: 0.0,
        counter_gaps: None,
        process_cpu_percent: None,
        reader_cpu_percent: None,
        temperature_c: None,
        driver_error: None,
        error: None,
    };
    let applied = match device.configure(&settings) {
        Ok(applied) => applied,
        Err(error) => {
            run.error = Some(format!("configure: {}", error.code()));
            return run;
        }
    };
    run.applied_rate = applied.sample_rate.0;
    let before = device.status();
    let cpu_before = cpu_times();
    let wall_before = Instant::now();
    let mut reader = match device.start_stream() {
        Ok(reader) => reader,
        Err(error) => {
            run.error = Some(format!("start_stream: {}", error.code()));
            return run;
        }
    };
    let started = Instant::now();
    let reading = read_for(reader.as_mut(), buffers, config.run, check_counter);
    let elapsed = started.elapsed();
    let wall = wall_before.elapsed();
    let cpu_after = cpu_times();
    let after = device.status();
    drop(reader);
    if let Err(error) = device.stop_stream() {
        run.error
            .get_or_insert_with(|| format!("stop_stream: {}", error.code()));
    }
    run.seconds = elapsed.as_secs_f64();
    run.samples = reading.samples;
    run.nominal = (applied.sample_rate.0 as f64 * run.seconds).round() as u64;
    run.reported_lost = reading.reported_lost;
    run.library_loss_events = loss_growth(&before, &after, LossOrigin::ReportedByLibrary);
    run.driver_loss_events = loss_growth(&before, &after, LossOrigin::DetectedByDriver);
    run.discontinuities = reading.discontinuities;
    run.timeouts = reading.timeouts;
    run.max_gap_ms = reading.max_gap.as_secs_f64() * 1_000.0;
    run.counter_gaps = check_counter.then_some(reading.counter_gaps);
    run.temperature_c = after.temperature.map(|t| f64::from(t.value.0));
    run.driver_error = after.last_error.as_ref().map(|e| e.code().to_owned());
    let percent = |used: Option<Duration>, earlier: Option<Duration>| {
        Some(100.0 * used?.saturating_sub(earlier?).as_secs_f64() / wall.as_secs_f64())
    };
    run.process_cpu_percent = percent(cpu_after.process, cpu_before.process);
    run.reader_cpu_percent = percent(cpu_after.thread, cpu_before.thread);
    if run.error.is_none() {
        run.error = reading.error;
    }
    run
}

/// Connects, streams a little and disconnects, `cycles` times.
fn connect_cycles(
    entry: DriverEntryPoint,
    descriptor: &DeviceDescriptor,
    config: &CampaignConfig,
    buffers: &mut Buffers,
) -> Step {
    let mut notes = Vec::new();
    let mut failure = None;
    let mut connect_ms = Vec::new();
    for cycle in 1..=config.cycles {
        let start = Instant::now();
        let mut device = match entry.connect(descriptor) {
            Ok(device) => device,
            Err(error) => {
                failure = Some(format!("cycle {cycle}: connect {}", error.code()));
                break;
            }
        };
        connect_ms.push(start.elapsed().as_secs_f64() * 1_000.0);
        let caps = device.capabilities().clone();
        let rate = rates_to_stream(config, &caps).first().copied();
        let format = caps.formats.first().map(|f| f.format);
        if let (Some(rate), Some(format)) = (rate, format) {
            let run = {
                let mut quick = config.clone();
                quick.run = Duration::from_millis(300);
                quick.contract_suite = false;
                stream_run(device.as_mut(), &quick, buffers, rate, format)
            };
            if run.error.is_some() || run.samples == 0 {
                failure = Some(format!(
                    "cycle {cycle}: no samples ({})",
                    run.error.unwrap_or_else(|| "silent stream".to_owned())
                ));
                let _ = device.disconnect();
                break;
            }
        }
        if let Err(error) = device.disconnect() {
            failure = Some(format!("cycle {cycle}: disconnect {}", error.code()));
            break;
        }
        // The unit must be free again: a second connect is the next cycle.
    }
    if !connect_ms.is_empty() {
        let max = connect_ms.iter().copied().fold(0.0, f64::max);
        let mean = connect_ms.iter().sum::<f64>() / connect_ms.len() as f64;
        notes.push(format!(
            "{} of {} cycles completed; connect took {mean:.0} ms on average, {max:.0} ms at most",
            connect_ms.len(),
            config.cycles
        ));
    }
    Step {
        name: "connect_cycles".to_owned(),
        outcome: failure.map_or(Outcome::Passed, Outcome::Failed),
        notes,
    }
}

fn round_trip(
    setting: &str,
    requested: String,
    result: Result<String, SdrHalError>,
    consistent: impl FnOnce(&str) -> bool,
) -> RoundTrip {
    match result {
        Ok(applied) => RoundTrip {
            setting: setting.to_owned(),
            requested,
            consistent: consistent(&applied),
            applied,
        },
        Err(error) => RoundTrip {
            setting: setting.to_owned(),
            requested,
            applied: error.code().to_owned(),
            consistent: false,
        },
    }
}

/// Applies frequencies, rates, gains and AGC modes one by one and checks the answer against the
/// status. The unit is configured, not streaming.
fn round_trips(device: &mut dyn Device, config: &CampaignConfig) -> Vec<RoundTrip> {
    let caps = device.capabilities().clone();
    let mut trips = Vec::new();
    let base = settings_for(
        config,
        &caps,
        rates_to_stream(config, &caps).first().copied().unwrap_or(0),
        caps.formats
            .first()
            .map_or(SampleFormat::Cf32, |f| f.format),
    );
    if device.configure(&base).is_err() {
        trips.push(RoundTrip {
            setting: "configure".to_owned(),
            requested: "the streaming base".to_owned(),
            applied: "refused".to_owned(),
            consistent: false,
        });
        return trips;
    }
    let low = caps.frequencies.min();
    let high = caps.frequencies.max();
    let mut frequencies: Vec<Hertz> = [low, Some(center_in_range(config, &caps)), high]
        .into_iter()
        .flatten()
        .collect();
    frequencies.dedup();
    for frequency in frequencies {
        let result = device.set_frequency(frequency).map(|f| f.0.to_string());
        let status = device.status().applied.map(|s| s.frequency.0.to_string());
        trips.push(round_trip(
            "frequency",
            format!("{} Hz", frequency.0),
            result,
            |applied| status.as_deref() == Some(applied),
        ));
    }
    let _ = device.set_frequency(center_in_range(config, &caps));
    let mut rates = rates_to_stream(config, &caps);
    rates.truncate(3);
    for rate in rates {
        let result = device
            .set_sample_rate(SamplesPerSecond(rate))
            .map(|r| r.0.to_string());
        let status = device.status().applied.map(|s| s.sample_rate.0.to_string());
        trips.push(round_trip(
            "sample_rate",
            format!("{rate} S/s"),
            result,
            |applied| status.as_deref() == Some(applied),
        ));
    }
    let mut gains = Vec::new();
    if let Some(overall) = &caps.gain.overall {
        gains.extend(overall.min().map(GainMode::Overall));
        gains.extend(overall.max().map(GainMode::Overall));
    }
    for preset in &caps.gain.presets {
        for index in [0, preset.max_index] {
            gains.push(GainMode::Preset {
                name: preset.name.clone(),
                index,
            });
        }
    }
    for gain in gains {
        let result = device.set_gain(&gain).map(|g| format!("{g:?}"));
        trips.push(round_trip("gain", format!("{gain:?}"), result, |applied| {
            // The unit may round an overall gain to its table; a preset comes back as asked.
            matches!(gain, GainMode::Overall(_)) || applied == format!("{gain:?}")
        }));
    }
    for mode in &caps.agc_modes {
        let agc = AgcSetting::Mode(mode.clone());
        let result = device.set_agc(&agc).map(|a| format!("{a:?}"));
        trips.push(round_trip("agc", format!("{agc:?}"), result, |applied| {
            applied == format!("{agc:?}")
        }));
    }
    let _ = device.set_agc(&AgcSetting::Off);
    trips
}

/// A retune while streaming, when the unit allows it: samples must keep flowing.
fn retune_while_streaming(
    device: &mut dyn Device,
    config: &CampaignConfig,
    buffers: &mut Buffers,
) -> Option<Step> {
    let caps = device.capabilities().clone();
    if !caps.streaming_changes.frequency {
        return None;
    }
    let rate = rates_to_stream(config, &caps).first().copied()?;
    let format = caps.formats.first()?.format;
    device
        .configure(&settings_for(config, &caps, rate, format))
        .ok()?;
    let mut reader = device.start_stream().ok()?;
    let mut notes = Vec::new();
    let mut failure = None;
    let low = caps.frequencies.min()?;
    let center = center_in_range(config, &caps);
    for target in [center, low, center] {
        match device.set_frequency(target) {
            Ok(applied) => {
                let reading = read_for(reader.as_mut(), buffers, Duration::from_millis(300), false);
                notes.push(format!(
                    "retune to {} Hz: {} samples afterwards",
                    applied.0, reading.samples
                ));
                if reading.samples == 0 || reading.error.is_some() {
                    failure = Some(format!("no samples after a retune to {} Hz", applied.0));
                }
            }
            Err(error) => failure = Some(format!("retune refused: {}", error.code())),
        }
    }
    drop(reader);
    let _ = device.stop_stream();
    Some(Step {
        name: "retune_while_streaming".to_owned(),
        outcome: failure.map_or(Outcome::Passed, Outcome::Failed),
        notes,
    })
}

fn bias_tee_step(device: &mut dyn Device, config: &CampaignConfig, buffers: &mut Buffers) -> Step {
    let name = "bias_tee".to_owned();
    let caps = device.capabilities().clone();
    if !caps.has_bias_tee() {
        let refused = device.set_bias_tee(false);
        return Step {
            name,
            outcome: if matches!(refused, Err(SdrHalError::Unsupported { .. })) {
                Outcome::NotRun(
                    "the unit declares no Bias-T; the command is refused as unsupported".to_owned(),
                )
            } else {
                Outcome::Failed(format!(
                    "the unit declares no Bias-T and the command answered {refused:?}"
                ))
            },
            notes: Vec::new(),
        };
    }
    if !config.bias_tee {
        return Step {
            name,
            outcome: Outcome::NotRun(
                "switching the Bias-T on was not authorised for this run".to_owned(),
            ),
            notes: Vec::new(),
        };
    }
    let mut notes = Vec::new();
    let mut failure = None;
    let state = |device: &dyn Device| {
        device
            .status()
            .bias_tee
            .map(|b| format!("{} ({:?})", if b.enabled { "on" } else { "off" }, b.origin))
    };
    notes.push(format!(
        "after connect: {}",
        state(device).unwrap_or_else(|| "not reported".to_owned())
    ));
    let rate = rates_to_stream(config, &caps).first().copied().unwrap_or(0);
    let format = caps
        .formats
        .first()
        .map_or(SampleFormat::Cf32, |f| f.format);
    let configured = device.configure(&settings_for(config, &caps, rate, format));
    if let Err(error) = configured {
        failure = Some(format!("configure: {}", error.code()));
    } else if let Ok(mut reader) = device.start_stream() {
        for enable in [true, false] {
            match device.set_bias_tee(enable) {
                Ok(applied) if applied == enable => {
                    let reading = read_for(reader.as_mut(), buffers, Duration::from_secs(2), false);
                    let status = device.status().bias_tee.map(|b| b.enabled);
                    notes.push(format!(
                        "set {}: {} samples in 2 s, status {}",
                        if enable { "on" } else { "off" },
                        reading.samples,
                        state(device).unwrap_or_else(|| "not reported".to_owned())
                    ));
                    if status != Some(enable) || reading.samples == 0 {
                        failure = Some(format!("Bias-T {enable}: status {status:?}"));
                    }
                }
                other => failure = Some(format!("Bias-T {enable}: answered {other:?}")),
            }
        }
        drop(reader);
        let _ = device.stop_stream();
    } else {
        failure = Some("start_stream failed".to_owned());
    }
    // Whatever happened, leave it off.
    let _ = device.set_bias_tee(false);
    Step {
        name,
        outcome: failure.map_or(Outcome::Passed, Outcome::Failed),
        notes,
    }
}

fn shell(command: &str) -> Result<(), String> {
    let status = if cfg!(windows) {
        Command::new("cmd").args(["/C", command]).status()
    } else {
        Command::new("sh").args(["-c", command]).status()
    };
    match status {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("`{command}` ended with {status}")),
        Err(error) => Err(format!("`{command}` did not start: {error}")),
    }
}

/// Unplug while streaming, then replug and stream again.
#[allow(clippy::too_many_lines)] // one linear sequence: unplug, observe, replug, observe
fn unplug_step(
    entry: DriverEntryPoint,
    descriptor: &DeviceDescriptor,
    config: &CampaignConfig,
    buffers: &mut Buffers,
) -> Step {
    let name = "unplug_replug".to_owned();
    let Some(hooks) = &config.unplug else {
        return Step {
            name,
            outcome: Outcome::NotRun(
                "no unplug and replug commands were given (SWR_HW_UNPLUG_CMD, SWR_HW_REPLUG_CMD)"
                    .to_owned(),
            ),
            notes: Vec::new(),
        };
    };
    let mut notes = Vec::new();
    let fail = |notes: Vec<String>, why: String| Step {
        name: "unplug_replug".to_owned(),
        outcome: Outcome::Failed(why),
        notes,
    };
    let mut device = match entry.connect(descriptor) {
        Ok(device) => device,
        Err(error) => return fail(notes, format!("connect: {}", error.code())),
    };
    let caps = device.capabilities().clone();
    let Some(rate) = rates_to_stream(config, &caps).first().copied() else {
        return fail(notes, "no sample rate to stream".to_owned());
    };
    let format = caps
        .formats
        .first()
        .map_or(SampleFormat::Cf32, |f| f.format);
    if let Err(error) = device.configure(&settings_for(config, &caps, rate, format)) {
        return fail(notes, format!("configure: {}", error.code()));
    }
    let mut reader = match device.start_stream() {
        Ok(reader) => reader,
        Err(error) => return fail(notes, format!("start_stream: {}", error.code())),
    };
    let before = read_for(reader.as_mut(), buffers, Duration::from_secs(2), false);
    notes.push(format!("{} samples before the unplug", before.samples));
    if let Err(why) = shell(&hooks.unplug) {
        return fail(notes, why);
    }
    let unplugged_at = Instant::now();
    let ended = loop {
        if unplugged_at.elapsed() > Duration::from_secs(30) {
            break None;
        }
        let format = reader.format();
        match reader.read(buffers.buffer(format), Duration::from_secs(1)) {
            Ok(_) | Err(StreamError::Timeout) => {}
            Err(error) => break Some(error),
        }
    };
    notes.push(format!(
        "reader ended with {ended:?} {:.0} ms after the unplug; status {:?}/{:?}",
        unplugged_at.elapsed().as_secs_f64() * 1_000.0,
        device.status().connection,
        device.status().stream
    ));
    let mut failure = None;
    if ended != Some(StreamError::Disconnected) {
        failure = Some(format!("the reader ended with {ended:?}, not Disconnected"));
    }
    if let Err(error) = device.disconnect() {
        failure.get_or_insert(format!("disconnect after the loss: {}", error.code()));
    }
    drop(reader);
    drop(device);
    // A replug command that reports an error may still have brought the unit back: note it and
    // let discovery decide.
    if let Err(why) = shell(&hooks.replug) {
        notes.push(format!("replug command: {why}"));
    }
    // The unit comes back: discovery must list it again (the same serial when it has one).
    let replug = Instant::now();
    let found = loop {
        let again = entry.discover().ok().and_then(|units| {
            units
                .into_iter()
                .find(|u| descriptor.serial.is_none() || u.serial == descriptor.serial)
        });
        if again.is_some() || replug.elapsed() > Duration::from_secs(30) {
            break again;
        }
        std::thread::sleep(Duration::from_millis(500));
    };
    match found {
        None => {
            failure.get_or_insert(
                "the unit was not discovered again within 30 s of the replug command".to_owned(),
            );
        }
        Some(unit) => {
            notes.push(format!(
                "discovered again {:.1} s after the replug command",
                replug.elapsed().as_secs_f64()
            ));
            match entry.connect(&unit) {
                Ok(mut device) => {
                    let run = {
                        let mut quick = config.clone();
                        quick.run = Duration::from_secs(2);
                        stream_run(device.as_mut(), &quick, buffers, rate, format)
                    };
                    notes.push(format!("{} samples after the replug", run.samples));
                    if run.error.is_some() || run.samples == 0 {
                        failure.get_or_insert(format!(
                            "no samples after the replug ({})",
                            run.error.unwrap_or_default()
                        ));
                    }
                    let _ = device.disconnect();
                }
                Err(error) => {
                    failure.get_or_insert(format!("connect after the replug: {}", error.code()));
                }
            }
        }
    }
    Step {
        name,
        outcome: failure.map_or(Outcome::Passed, Outcome::Failed),
        notes,
    }
}

/// Runs the campaign on one unit. The unit must be free; it is left closed (and the Bias-T off).
///
/// Nothing here panics on a device failure: a failure is recorded in the report. The campaign
/// stops early only when the unit cannot be opened at all.
#[must_use]
pub fn run_campaign(
    entry: DriverEntryPoint,
    descriptor: &DeviceDescriptor,
    config: &CampaignConfig,
) -> CampaignReport {
    let mut report = CampaignReport {
        started: started_stamp(),
        driver: descriptor.driver.as_str().to_owned(),
        manufacturer: descriptor.manufacturer.clone(),
        model: descriptor.model.clone(),
        serial: descriptor.serial.as_deref().map(mask),
        simulated: descriptor.simulated,
        host: config.host.clone(),
        library: config.library.clone(),
        firmware: config.firmware.clone(),
        capabilities: CapabilitySummary::default(),
        contract: None,
        streams: Vec::new(),
        round_trips: Vec::new(),
        steps: Vec::new(),
        notes: config.notes.clone(),
    };
    let mut buffers = Buffers::new();

    if config.contract_suite {
        let suite = run_contract_suite(&ContractTarget::new(
            &format!("{} campaign", descriptor.driver.as_str()),
            entry,
            descriptor,
        ));
        report.contract = Some(ContractSummary {
            checks: suite.checks,
            violations: suite
                .violations
                .iter()
                .map(|v| format!("[{}] {}", v.check, v.detail))
                .collect(),
        });
    }

    let mut device = match entry.connect(descriptor) {
        Ok(device) => device,
        Err(error) => {
            report.steps.push(Step {
                name: "connect".to_owned(),
                outcome: Outcome::Failed(error.code().to_owned()),
                notes: Vec::new(),
            });
            return report;
        }
    };
    let caps = device.capabilities().clone();
    report.capabilities = summarize(&caps);

    for rate in rates_to_stream(config, &caps) {
        for format in caps.formats.iter().map(|f| f.format) {
            report.streams.push(stream_run(
                device.as_mut(),
                config,
                &mut buffers,
                rate,
                format,
            ));
        }
    }
    report.round_trips = round_trips(device.as_mut(), config);
    report.steps.extend(retune_while_streaming(
        device.as_mut(),
        config,
        &mut buffers,
    ));
    report
        .steps
        .push(bias_tee_step(device.as_mut(), config, &mut buffers));
    if let Err(error) = device.disconnect() {
        report.steps.push(Step {
            name: "disconnect".to_owned(),
            outcome: Outcome::Failed(error.code().to_owned()),
            notes: Vec::new(),
        });
    }
    drop(device);

    report
        .steps
        .push(connect_cycles(entry, descriptor, config, &mut buffers));
    report
        .steps
        .push(unplug_step(entry, descriptor, config, &mut buffers));
    report
}
