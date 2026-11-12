// SPDX-License-Identifier: GPL-3.0-or-later

//! The contract suite against the simulated driver in every profile, and the behavior of the
//! simulated driver itself: identity, generator through the contract, pacing, bounded memory and
//! fault injection. Level 1: no hardware, no native library.

#![cfg(feature = "driver-simulated")]
#![allow(clippy::unwrap_used, clippy::cast_precision_loss)]

use std::f64::consts::TAU;
use std::time::{Duration, Instant};

use swr_sdr_hal::contract::{
    AgcSetting, Cf32, ConnectionState, Cu8, Decibels, Device, DeviceSettings, GainMode, Hertz,
    SampleBuffer, SampleFormat, SamplesPerSecond, StreamError, StreamReader, StreamState,
};
use swr_sdr_hal::simulated::{
    self, InstalledUnit, Pacing, Profile, SignalConfig, SimulatedUnit, Tone,
};
use swr_sdr_hal::testing::{ContractTarget, run_contract_suite};
use swr_sdr_hal::{DriverId, SdrHalError};

const CENTER: u64 = 137_100_000;
const TIMEOUT: Duration = Duration::from_secs(2);

fn install(id: &str, profile: Profile, pacing: Pacing, signal: SignalConfig) -> InstalledUnit {
    simulated::install(SimulatedUnit {
        id: id.to_owned(),
        profile,
        signal,
        pacing,
    })
    .unwrap()
}

fn suite(id: &str, profile: Profile, pacing: Pacing) {
    let unit = install(id, profile, pacing, SignalConfig::default());
    let mut target = ContractTarget::new(id, simulated::entry_point(), unit.descriptor());
    if pacing == Pacing::RealTime {
        // Small blocks so that the real-time stream fills them quickly.
        target.block_samples = 1_024;
    }
    let report = run_contract_suite(&target);
    assert!(report.passed(), "{report}");
    assert!(report.checks > 50, "{report}");
}

// Entry points of the suite: one per profile and pacing. A driver joins with one such test.

#[test]
fn contract_full_profile_unpaced() {
    suite("contract-full", Profile::Full, Pacing::Unpaced);
}

#[test]
fn contract_minimal_profile_unpaced() {
    suite("contract-minimal", Profile::Minimal, Pacing::Unpaced);
}

#[test]
fn contract_full_profile_real_time() {
    suite("contract-full-rt", Profile::Full, Pacing::RealTime);
}

#[test]
fn contract_minimal_profile_real_time() {
    suite("contract-minimal-rt", Profile::Minimal, Pacing::RealTime);
}

#[test]
fn the_registry_entry_point_is_the_simulated_driver() {
    let entry = swr_sdr_hal::find("simulated").unwrap();
    assert_eq!(entry.entry_point().unwrap(), simulated::entry_point());
}

#[test]
fn every_simulated_unit_is_identifiable_as_simulated() {
    let _unit = install(
        "identity",
        Profile::Minimal,
        Pacing::Unpaced,
        SignalConfig::default(),
    );
    let found = simulated::entry_point().discover().unwrap();
    assert!(found.iter().any(|d| d.path == "simulated:demo"));
    assert!(found.iter().any(|d| d.path == "simulated:identity"));
    for d in found {
        assert_eq!(d.driver, DriverId::Simulated);
        assert!(d.simulated);
        assert_eq!(d.manufacturer, simulated::MANUFACTURER);
        assert!(d.model.starts_with("Simulated SDR"), "{}", d.model);
        assert!(d.path.starts_with(simulated::PATH_PREFIX));
    }
}

#[test]
fn install_refuses_invalid_or_repeated_identifiers() {
    let unit = install(
        "repeated",
        Profile::Minimal,
        Pacing::Unpaced,
        SignalConfig::default(),
    );
    let again = SimulatedUnit::new("repeated", Profile::Full);
    assert!(simulated::install(again).is_none());
    assert!(simulated::install(SimulatedUnit::new("bad id", Profile::Full)).is_none());
    assert!(simulated::faults(unit.descriptor()).is_some());
    assert!(simulated::uninstall(unit.descriptor()));
    assert!(!simulated::uninstall(unit.descriptor()));
    assert_eq!(
        simulated::entry_point().connect(unit.descriptor()).err(),
        Some(SdrHalError::DeviceNotFound)
    );
}

fn settings(format: SampleFormat) -> DeviceSettings {
    DeviceSettings {
        frequency: Hertz(CENTER),
        sample_rate: SamplesPerSecond(1_000_000),
        bandwidth: None,
        gain: GainMode::Overall(Decibels(0.0)),
        agc: AgcSetting::Off,
        bias_tee: false,
        format,
        device_settings: Vec::new(),
    }
}

fn open(unit: &InstalledUnit, settings: &DeviceSettings) -> Box<dyn Device> {
    let mut device = simulated::entry_point().connect(unit.descriptor()).unwrap();
    device.configure(settings).unwrap();
    device
}

fn read_cf32(reader: &mut dyn StreamReader, n: usize) -> Vec<Cf32> {
    let mut out = vec![Cf32::default(); n];
    let info = reader
        .read(SampleBuffer::from(&mut out[..]), TIMEOUT)
        .unwrap();
    assert_eq!(info.samples, n);
    out
}

/// Normalized single-bin transform at `offset_hz` for a 1 MS/s stream.
fn magnitude(samples: &[Cf32], offset_hz: f64) -> f64 {
    let (mut re, mut im) = (0.0, 0.0);
    for (n, s) in samples.iter().enumerate() {
        let (sin, cos) = (-TAU * offset_hz * n as f64 / 1e6).sin_cos();
        re += f64::from(s.re) * cos - f64::from(s.im) * sin;
        im += f64::from(s.re) * sin + f64::from(s.im) * cos;
    }
    (re * re + im * im).sqrt() / samples.len() as f64
}

fn tone_signal() -> SignalConfig {
    SignalConfig {
        tones: vec![Tone {
            frequency: Hertz(CENTER + 100_000),
            level_dbfs: -20.0,
        }],
        noise_dbfs: None,
        seed: 3,
        sweep: None,
    }
}

#[test]
fn the_stream_follows_frequency_and_gain_while_streaming() {
    let unit = install("follow", Profile::Full, Pacing::Unpaced, tone_signal());
    let mut device = open(&unit, &settings(SampleFormat::Cf32));
    let mut reader = device.start_stream().unwrap();
    let tone = 10_f64.powf(-20.0 / 20.0);

    let block = read_cf32(reader.as_mut(), 10_000);
    assert!((magnitude(&block, 100_000.0) - tone).abs() < tone * 0.02);

    // Tuning 50 kHz up moves the tone to +50 kHz.
    device.set_frequency(Hertz(CENTER + 50_000)).unwrap();
    let block = read_cf32(reader.as_mut(), 10_000);
    assert!((magnitude(&block, 50_000.0) - tone).abs() < tone * 0.02);
    assert!(magnitude(&block, 100_000.0) < tone * 0.02);

    // Tuning 700 kHz away leaves the tone outside the passband.
    device.set_frequency(Hertz(CENTER + 700_000)).unwrap();
    let block = read_cf32(reader.as_mut(), 1_000);
    assert!(block.iter().all(|s| s.re == 0.0 && s.im == 0.0));

    // Back in band, 10 dB more gain: 10 dB more level.
    device.set_frequency(Hertz(CENTER)).unwrap();
    device.set_gain(&GainMode::Overall(Decibels(10.0))).unwrap();
    let block = read_cf32(reader.as_mut(), 10_000);
    let louder = 10_f64.powf(-10.0 / 20.0);
    assert!((magnitude(&block, 100_000.0) - louder).abs() < louder * 0.02);

    // Excessive gain clips at full scale.
    device.set_gain(&GainMode::Overall(Decibels(45.0))).unwrap();
    let block = read_cf32(reader.as_mut(), 1_000);
    assert!(block.iter().all(|s| s.re.abs() <= 1.0 && s.im.abs() <= 1.0));
    assert!(block.iter().any(|s| (s.re - 1.0).abs() < f32::EPSILON));
}

#[test]
fn the_same_seed_gives_the_same_stream() {
    let a = install(
        "seed-a",
        Profile::Full,
        Pacing::Unpaced,
        SignalConfig::default(),
    );
    let b = install(
        "seed-b",
        Profile::Full,
        Pacing::Unpaced,
        SignalConfig::default(),
    );
    let mut first = open(&a, &settings(SampleFormat::Cf32));
    let mut second = open(&b, &settings(SampleFormat::Cf32));
    let x = read_cf32(first.start_stream().unwrap().as_mut(), 4_096);
    let y = read_cf32(second.start_stream().unwrap().as_mut(), 4_096);
    assert_eq!(x, y);
}

#[test]
fn every_format_of_the_enumeration_is_delivered() {
    let unit = install("formats", Profile::Full, Pacing::Unpaced, tone_signal());
    for format in [SampleFormat::Cu8, SampleFormat::Cs16, SampleFormat::Cf32] {
        let mut device = open(&unit, &settings(format));
        let mut reader = device.start_stream().unwrap();
        assert_eq!(reader.format(), format);
        let mut bytes = [Cu8::default(); 64];
        let mut shorts = [swr_sdr_hal::contract::Cs16::default(); 64];
        let mut floats = [Cf32::default(); 64];
        let buffer = match format {
            SampleFormat::Cu8 => SampleBuffer::from(&mut bytes[..]),
            SampleFormat::Cs16 => SampleBuffer::from(&mut shorts[..]),
            SampleFormat::Cf32 => SampleBuffer::from(&mut floats[..]),
        };
        assert_eq!(reader.read(buffer, TIMEOUT).unwrap().samples, 64);
    }
}

#[test]
fn real_time_pacing_follows_the_sample_rate() {
    let unit = install(
        "pacing",
        Profile::Minimal,
        Pacing::RealTime,
        SignalConfig::default(),
    );
    let mut device = simulated::entry_point().connect(unit.descriptor()).unwrap();
    let mut s = settings(SampleFormat::Cu8);
    s.sample_rate = SamplesPerSecond(250_000);
    s.gain = GainMode::Stages(Vec::new());
    device.configure(&s).unwrap();
    let mut reader = device.start_stream().unwrap();
    let mut block = vec![Cu8::default(); 25_000];
    let started = Instant::now();
    let mut samples = 0;
    while samples < 100_000 {
        let info = reader
            .read(SampleBuffer::from(&mut block[..]), TIMEOUT)
            .unwrap();
        assert!(!info.discontinuity);
        samples += info.samples;
    }
    // 100 000 samples at 250 kS/s take 400 ms; generous upper bound for slow runners.
    let elapsed = started.elapsed();
    assert!(elapsed >= Duration::from_millis(380), "{elapsed:?}");
    assert!(elapsed < Duration::from_secs(3), "{elapsed:?}");
}

#[test]
fn a_late_reader_loses_counted_samples_and_nothing_accumulates() {
    let unit = install(
        "late",
        Profile::Minimal,
        Pacing::RealTime,
        SignalConfig::default(),
    );
    let mut device = simulated::entry_point().connect(unit.descriptor()).unwrap();
    let mut s = settings(SampleFormat::Cu8);
    s.sample_rate = SamplesPerSecond(250_000);
    s.gain = GainMode::Stages(Vec::new());
    device.configure(&s).unwrap();
    let mut reader = device.start_stream().unwrap();
    // The window is half a second (125 000 samples) at this rate; stop reading for 1 s.
    std::thread::sleep(Duration::from_secs(1));
    let mut block = vec![Cu8::default(); 200_000];
    let info = reader
        .read(SampleBuffer::from(&mut block[..]), Duration::ZERO)
        .unwrap();
    assert!(info.discontinuity);
    let lost = info.samples_lost.unwrap();
    assert!(lost >= 100_000, "{lost}");
    // At most the window is delivered: nothing was buffered beyond it.
    assert!(info.samples <= 125_000, "{}", info.samples);
    let counter = device.status().sample_loss[0];
    assert_eq!(counter.events, Some(1));
    assert_eq!(counter.samples, Some(lost));
}

#[test]
fn fault_busy_and_permission_on_open() {
    let unit = install(
        "fault-open",
        Profile::Minimal,
        Pacing::Unpaced,
        SignalConfig::default(),
    );
    let entry = simulated::entry_point();
    unit.faults().set_busy_on_open(true);
    assert_eq!(
        entry.connect(unit.descriptor()).err(),
        Some(SdrHalError::DeviceBusy)
    );
    unit.faults().set_busy_on_open(false);
    unit.faults().set_permission_denied(true);
    assert_eq!(
        entry.connect(unit.descriptor()).err(),
        Some(SdrHalError::PermissionDenied)
    );
    unit.faults().clear();
    assert!(entry.connect(unit.descriptor()).is_ok());
}

#[test]
fn fault_slow_open() {
    let unit = install(
        "fault-slow",
        Profile::Minimal,
        Pacing::Unpaced,
        SignalConfig::default(),
    );
    unit.faults().set_open_delay(Duration::from_millis(200));
    let started = Instant::now();
    let device = simulated::entry_point().connect(unit.descriptor());
    assert!(device.is_ok());
    assert!(started.elapsed() >= Duration::from_millis(200));
}

#[test]
fn fault_disconnection_while_streaming() {
    let unit = install(
        "fault-lost",
        Profile::Full,
        Pacing::Unpaced,
        SignalConfig::default(),
    );
    let mut device = open(&unit, &settings(SampleFormat::Cf32));
    let mut reader = device.start_stream().unwrap();
    read_cf32(reader.as_mut(), 16);
    unit.faults().disconnect();
    let mut block = [Cf32::default(); 16];
    assert_eq!(
        reader.read(SampleBuffer::from(&mut block[..]), TIMEOUT),
        Err(StreamError::Disconnected)
    );
    let status = device.status();
    assert_eq!(status.connection, ConnectionState::Lost);
    assert_eq!(status.stream, StreamState::Stopped);
    assert_eq!(status.last_error, Some(SdrHalError::Disconnected));
    assert_eq!(
        device.set_frequency(Hertz(CENTER)),
        Err(SdrHalError::Disconnected)
    );
    // Disconnect still succeeds; the unit can be opened again (plugged back in).
    device.disconnect().unwrap();
    drop(device);
    let device = simulated::entry_point().connect(unit.descriptor()).unwrap();
    assert_eq!(device.status().connection, ConnectionState::Connected);
}

#[test]
fn fault_read_timeout() {
    let unit = install(
        "fault-timeout",
        Profile::Full,
        Pacing::Unpaced,
        SignalConfig::default(),
    );
    let mut device = open(&unit, &settings(SampleFormat::Cf32));
    let mut reader = device.start_stream().unwrap();
    unit.faults().set_read_timeout(true);
    let mut block = [Cf32::default(); 16];
    let started = Instant::now();
    assert_eq!(
        reader.read(
            SampleBuffer::from(&mut block[..]),
            Duration::from_millis(100)
        ),
        Err(StreamError::Timeout)
    );
    let elapsed = started.elapsed();
    assert!(elapsed >= Duration::from_millis(100), "{elapsed:?}");
    assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
    // A timeout is recoverable: the stream continues once the fault is cleared.
    unit.faults().set_read_timeout(false);
    let info = reader
        .read(SampleBuffer::from(&mut block[..]), TIMEOUT)
        .unwrap();
    assert_eq!(info.sequence, 0);
    assert_eq!(device.status().stream, StreamState::Streaming);
}

#[test]
fn fault_sample_loss() {
    let unit = install(
        "fault-loss",
        Profile::Full,
        Pacing::Unpaced,
        SignalConfig::default(),
    );
    let mut device = open(&unit, &settings(SampleFormat::Cf32));
    let mut reader = device.start_stream().unwrap();
    let mut block = [Cf32::default(); 16];
    let first = reader
        .read(SampleBuffer::from(&mut block[..]), TIMEOUT)
        .unwrap();
    assert!(!first.discontinuity && first.samples_lost.is_none());
    unit.faults().lose_samples(5_000);
    let gap = reader
        .read(SampleBuffer::from(&mut block[..]), TIMEOUT)
        .unwrap();
    assert!(gap.discontinuity);
    assert_eq!(gap.samples_lost, Some(5_000));
    assert_eq!(gap.sequence, 1);
    let next = reader
        .read(SampleBuffer::from(&mut block[..]), TIMEOUT)
        .unwrap();
    assert!(!next.discontinuity);
    let counter = device.status().sample_loss[0];
    assert_eq!((counter.events, counter.samples), (Some(1), Some(5_000)));
}

#[test]
fn the_full_profile_revises_its_capabilities_with_the_sample_rate() {
    let unit = install(
        "revision",
        Profile::Full,
        Pacing::Unpaced,
        SignalConfig::default(),
    );
    let mut device = open(&unit, &settings(SampleFormat::Cf32));
    let revision = device.capabilities().revision;
    device.set_sample_rate(SamplesPerSecond(2_000_000)).unwrap();
    assert_eq!(device.capabilities().revision, revision + 1);
    let max = device
        .capabilities()
        .bandwidths
        .as_ref()
        .and_then(swr_sdr_hal::contract::ValueSet::max);
    assert_eq!(max, Some(Hertz(2_000_000)));
    // The same rate again changes nothing.
    device.set_sample_rate(SamplesPerSecond(2_000_000)).unwrap();
    assert_eq!(device.capabilities().revision, revision + 1);
}

#[test]
fn the_bias_tee_output_follows_the_commands_and_outlives_the_device() {
    let unit = install(
        "sim-bias-output",
        Profile::Full,
        Pacing::Unpaced,
        SignalConfig::default(),
    );
    let faults = unit.faults();
    assert!(
        !faults.bias_tee_output(),
        "a unit starts with its Bias-T off"
    );
    let mut device = open(&unit, &settings(SampleFormat::Cu8));
    assert!(!faults.bias_tee_output());
    assert!(device.set_bias_tee(true).unwrap());
    assert!(faults.bias_tee_output());
    // Releasing the device does not switch the output off: only a command does, as on real units.
    device.disconnect().unwrap();
    drop(device);
    assert!(faults.bias_tee_output());
    // A unit without a Bias-T never has its output powered.
    let plain = install(
        "sim-bias-plain",
        Profile::Minimal,
        Pacing::Unpaced,
        SignalConfig::default(),
    );
    let mut device = simulated::entry_point()
        .connect(plain.descriptor())
        .unwrap();
    assert!(device.set_bias_tee(true).is_err());
    assert!(!plain.faults().bias_tee_output());
    simulated::uninstall(unit.descriptor());
    simulated::uninstall(plain.descriptor());
}
