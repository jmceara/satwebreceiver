// SPDX-License-Identifier: GPL-3.0-or-later

//! Level 2 (real hardware): the Airspy driver on a real Airspy R0/R2 (task 041) or Airspy Mini
//! (task 042; docs/hardware/airspy.md#real-hardware-tests).
//!
//! Run on the machine the receiver is plugged into, with libairspy installed:
//!
//! ```text
//! cargo test -p swr-sdr-hal --features driver-airspy --test hw_airspy -- --ignored hw_ --nocapture --test-threads 1
//! ```
//!
//! `SWR_HW_DEVICE` is the serial of the unit (hexadecimal, as Discovery prints it) when more than
//! one is connected; `SWR_HW_MODEL` (`Airspy R0/R2` or `Airspy Mini`) makes the identification
//! test check that model. Two tests need the operator: `hw_airspy_unplug_while_streaming` (unplug the
//! unit when asked) and `hw_airspy_busy_in_another_program` (set `SWR_HW_BUSY_RX` to the path of `airspy_rx`; the test starts it). Every run is recorded in the device document (equipment, firmware,
//! platform, date, result).

#![cfg(feature = "driver-airspy")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::cast_precision_loss
)]

use std::time::{Duration, Instant};

use swr_sdr_hal::contract::{
    AgcSetting, Cf32, Cs16, Device, DeviceDescriptor, DeviceSettings, GainLevel, GainMode,
    GainScale, Hertz, LossOrigin, SampleBuffer, SampleFormat, SamplesPerSecond, StageGain,
    StreamError, StreamReader, ValueSet,
};
use swr_sdr_hal::testing::{ContractTarget, run_contract_suite};
use swr_sdr_hal::{DriverEntryPoint, DriverId, SdrHalError, find};

/// Center frequency of the streaming tests (any value inside the range does).
const CENTER: Hertz = Hertz(137_100_000);
/// Duration of each streaming run.
const RUN: Duration = Duration::from_secs(5);

fn entry() -> DriverEntryPoint {
    find(DriverId::Airspy.as_str())
        .and_then(|d| d.entry_point())
        .expect("the airspy driver is compiled in")
}

/// The unit under test: `SWR_HW_DEVICE`, or the only unit Discovery reports.
fn unit() -> DeviceDescriptor {
    let units = entry().discover().expect("discovery");
    for unit in &units {
        println!("discovered: {unit:?}");
    }
    let wanted = std::env::var("SWR_HW_DEVICE").ok();
    units
        .into_iter()
        .find(|u| {
            wanted.as_deref().is_none_or(|w| {
                u.serial
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case(w))
            })
        })
        .expect("an Airspy unit is connected (set SWR_HW_DEVICE when there are several)")
}

fn open() -> Box<dyn Device> {
    entry().connect(&unit()).expect("connect")
}

fn rates(device: &dyn Device) -> Vec<SamplesPerSecond> {
    match &device.capabilities().sample_rates {
        ValueSet::List(rates) => rates.clone(),
        other @ ValueSet::Ranges(_) => {
            panic!("the driver lists the rates of the unit, got {other:?}")
        }
    }
}

fn settings(rate: SamplesPerSecond, format: SampleFormat) -> DeviceSettings {
    DeviceSettings {
        frequency: CENTER,
        sample_rate: rate,
        bandwidth: None,
        gain: GainMode::Preset {
            name: "linearity".into(),
            index: 10,
        },
        agc: AgcSetting::Off,
        bias_tee: false,
        format,
        device_settings: Vec::new(),
    }
}

/// Reads for `duration`; returns samples read, samples reported lost and the reads' total time.
fn stream_for(reader: &mut dyn StreamReader, duration: Duration) -> (u64, u64, Duration) {
    let mut int_buffer = vec![Cs16::default(); 65_536];
    let mut float_buffer = vec![Cf32::default(); 65_536];
    let start = Instant::now();
    let (mut read, mut lost) = (0u64, 0u64);
    while start.elapsed() < duration {
        let buffer = match reader.format() {
            SampleFormat::Cs16 => SampleBuffer::from(&mut int_buffer[..]),
            _ => SampleBuffer::from(&mut float_buffer[..]),
        };
        match reader.read(buffer, Duration::from_secs(1)) {
            Ok(info) => {
                read += info.samples as u64;
                lost += info.samples_lost.unwrap_or(0);
            }
            Err(StreamError::Timeout) => {}
            Err(error) => panic!("stream ended: {error}"),
        }
    }
    (read, lost, start.elapsed())
}

#[test]
#[ignore = "hardware: airspy"]
fn hw_airspy_contract_suite() {
    let mut target = ContractTarget::new("airspy (hardware)", entry(), &unit());
    target.block_samples = 65_536;
    let report = run_contract_suite(&target);
    println!("{report}");
    assert!(report.passed(), "{report}");
}

#[test]
#[ignore = "hardware: airspy"]
fn hw_airspy_identification() {
    let device = open();
    let descriptor = device.descriptor();
    println!("descriptor: {descriptor:?}");
    println!("capabilities: {:#?}", device.capabilities());
    assert_eq!(descriptor.manufacturer, "Airspy");
    assert!(
        ["Airspy R0/R2", "Airspy Mini"].contains(&descriptor.model.as_str()),
        "a supported model: {}",
        descriptor.model
    );
    if let Ok(expected) = std::env::var("SWR_HW_MODEL") {
        assert_eq!(descriptor.model, expected);
    }
    assert!(device.capabilities().has_bias_tee());
    assert_ne!(rates(device.as_ref()), Vec::new());
    let status = device.status();
    assert_eq!(
        status.bias_tee.map(|b| b.enabled),
        Some(false),
        "opened with the Bias-T off"
    );
}

/// Streams each reported rate in each format; prints the rates, losses and time spent reading
/// (the record of the sample type choice, docs/hardware/airspy.md#sample-type).
#[test]
#[ignore = "hardware: airspy"]
fn hw_airspy_streaming_at_each_rate() {
    let mut device = open();
    for rate in rates(device.as_ref()) {
        for format in [SampleFormat::Cs16, SampleFormat::Cf32] {
            device.configure(&settings(rate, format)).unwrap();
            let mut reader = device.start_stream().unwrap();
            let (read, lost, elapsed) = stream_for(reader.as_mut(), RUN);
            drop(reader);
            device.stop_stream().unwrap();
            let expected = rate.0 as f64 * elapsed.as_secs_f64();
            let counters = device.status().sample_loss;
            println!(
                "rate {} S/s, {format}: read {read} samples in {:.2} s ({:.1} % of nominal), lost {lost} (reads); counters {counters:?}",
                rate.0,
                elapsed.as_secs_f64(),
                100.0 * read as f64 / expected
            );
            assert!(
                read as f64 > 0.9 * expected,
                "{format} at {} S/s delivered {read} of about {expected:.0} samples",
                rate.0
            );
            assert!(
                counters
                    .iter()
                    .any(|c| c.origin == LossOrigin::ReportedByLibrary)
            );
            assert!(
                counters
                    .iter()
                    .any(|c| c.origin == LossOrigin::DetectedByDriver)
            );
        }
    }
}

#[test]
#[ignore = "hardware: airspy"]
fn hw_airspy_each_gain_stage_preset_and_agc_switch() {
    let mut device = open();
    let rate = rates(device.as_ref())[0];
    device
        .configure(&settings(rate, SampleFormat::Cs16))
        .unwrap();
    let mut reader = device.start_stream().unwrap();
    let gain = device.capabilities().gain.clone();
    for stage in &gain.stages {
        let GainScale::Index { max } = stage.scale else {
            panic!("index stages");
        };
        for level in [0, max] {
            let command = GainMode::Stages(vec![StageGain {
                stage: stage.name.clone(),
                level: GainLevel::Index(level),
            }]);
            let applied = device.set_gain(&command).unwrap();
            println!("stage {} = {level}: {applied:?}", stage.name);
            stream_for(reader.as_mut(), Duration::from_millis(200));
        }
    }
    for preset in &gain.presets {
        for index in [0, preset.max_index] {
            let command = GainMode::Preset {
                name: preset.name.clone(),
                index,
            };
            assert_eq!(device.set_gain(&command).unwrap(), command);
            stream_for(reader.as_mut(), Duration::from_millis(200));
        }
    }
    for mode in device.capabilities().agc_modes.clone() {
        let agc = AgcSetting::Mode(mode);
        assert_eq!(device.set_agc(&agc).unwrap(), agc);
        stream_for(reader.as_mut(), Duration::from_millis(200));
    }
    device.set_agc(&AgcSetting::Off).unwrap();
}

#[test]
#[ignore = "hardware: airspy (operator unplugs the unit)"]
fn hw_airspy_unplug_while_streaming() {
    let mut device = open();
    let rate = rates(device.as_ref())[0];
    device
        .configure(&settings(rate, SampleFormat::Cs16))
        .unwrap();
    let mut reader = device.start_stream().unwrap();
    println!("unplug the unit now (30 s)");
    let mut buffer = vec![Cs16::default(); 65_536];
    let deadline = Instant::now() + Duration::from_secs(30);
    let ended = loop {
        assert!(Instant::now() < deadline, "the unit was not unplugged");
        match reader.read(SampleBuffer::from(&mut buffer[..]), Duration::from_secs(1)) {
            Ok(_) | Err(StreamError::Timeout) => {}
            Err(error) => break error,
        }
    };
    println!("reader ended with {ended:?}; status {:?}", device.status());
    assert_eq!(ended, StreamError::Disconnected);
    assert_eq!(device.disconnect(), Ok(()));
}

/// The unit is discovered while free, then another program (`airspy_rx`, the path in
/// `SWR_HW_BUSY_RX`) takes it: on Windows the library then leaves it out of its list, and the driver
/// tells "in use elsewhere" from "unplugged" by the serial it saw earlier in this process. A unit
/// that was already busy when the process started cannot be told from an absent one.
#[test]
#[ignore = "hardware: airspy (SWR_HW_BUSY_RX is the path of airspy_rx)"]
fn hw_airspy_busy_in_another_program() {
    let rx = std::env::var("SWR_HW_BUSY_RX").expect("set SWR_HW_BUSY_RX to the path of airspy_rx");
    let descriptor = unit();
    let mut other = std::process::Command::new(rx)
        .args(["-r", "NUL", "-f", "137.1", "-t", "0"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("airspy_rx starts");
    std::thread::sleep(Duration::from_secs(3));
    assert!(
        other.try_wait().unwrap().is_none(),
        "airspy_rx must be running on the unit"
    );
    let result = entry().connect(&descriptor);
    other.kill().unwrap();
    let _ = other.wait();
    println!("connect while busy: {:?}", result.as_ref().err());
    assert_eq!(result.err(), Some(SdrHalError::DeviceBusy));
    std::thread::sleep(Duration::from_secs(1));
    entry()
        .connect(&descriptor)
        .expect("free again after airspy_rx ends");
}
