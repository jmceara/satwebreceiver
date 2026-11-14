// SPDX-License-Identifier: GPL-3.0-or-later

//! Level 2 (real hardware): the RTL-SDR driver on a real RTL2832U unit (task 040;
//! docs/hardware/rtl-sdr.md#real-hardware-tests).
//!
//! Run on the machine the receiver is plugged into, with librtlsdr installed (the RTL-SDR Blog
//! library):
//!
//! ```text
//! cargo test -p swr-sdr-hal --features driver-rtlsdr --test hw_rtlsdr -- --ignored hw_ --nocapture --test-threads 1
//! ```
//!
//! `SWR_HW_DEVICE` is the serial of the unit when more than one is connected. The contract suite
//! switches the Bias-T (GPIO 0) on and off: run it only with nothing DC-shorted on the antenna
//! port. Two tests need the operator or a tool: `hw_rtlsdr_unplug_while_streaming` (unplug the
//! unit when asked) and `hw_rtlsdr_busy_in_another_program` (`SWR_HW_BUSY_RX` is the path of
//! `rtl_test`, default `rtl_test` on the `PATH`; the test starts it). Every run is recorded in the
//! device document (equipment, library, platform, date, result).

#![cfg(feature = "driver-rtlsdr")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::cast_precision_loss
)]

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use swr_sdr_hal::contract::{
    AgcSetting, Cu8, Device, DeviceDescriptor, DeviceSetting, DeviceSettings, GainMode, Hertz,
    LossOrigin, SampleBuffer, SampleFormat, SamplesPerSecond, SettingValue, StreamError,
    StreamReader, ValueSet,
};
use swr_sdr_hal::testing::{ContractTarget, run_contract_suite};
use swr_sdr_hal::{DriverEntryPoint, DriverId, SdrHalError, find};

/// Center frequency of the streaming tests (any value inside the tuner range does).
const CENTER: Hertz = Hertz(137_100_000);
/// Duration of each streaming run.
const RUN: Duration = Duration::from_secs(5);
/// Rates streamed: both ends of each resampler range, the common rates in between, 2.4 MS/s (the
/// stable maximum of the RTL-SDR Blog V3 datasheet) and the rates above it, where the header
/// warns that samples may be lost.
const RATES: [u64; 9] = [
    225_001, 300_000, 900_001, 1_024_000, 2_048_000, 2_400_000, 2_560_000, 2_880_000, 3_200_000,
];
/// Highest rate the pass criterion applies to.
const STABLE_RATE: u64 = 2_400_000;

fn entry() -> DriverEntryPoint {
    find(DriverId::RtlSdr.as_str())
        .and_then(|d| d.entry_point())
        .expect("the rtlsdr driver is compiled in")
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
            wanted
                .as_deref()
                .is_none_or(|w| u.serial.as_deref() == Some(w))
        })
        .expect("an RTL-SDR unit is connected (set SWR_HW_DEVICE when there are several)")
}

fn open() -> Box<dyn Device> {
    entry().connect(&unit()).expect("connect")
}

/// The lowest gain of the table, or no gain on a tuner without one.
fn lowest_gain(device: &dyn Device) -> GainMode {
    match &device.capabilities().gain.overall {
        Some(set) => GainMode::Overall(set.min().expect("a gain table")),
        None => GainMode::Stages(Vec::new()),
    }
}

fn settings(device: &dyn Device, rate: u64, test_mode: bool) -> DeviceSettings {
    DeviceSettings {
        frequency: CENTER,
        sample_rate: SamplesPerSecond(rate),
        bandwidth: None,
        gain: lowest_gain(device),
        agc: AgcSetting::Off,
        bias_tee: false,
        format: SampleFormat::Cu8,
        device_settings: vec![DeviceSetting {
            key: "test_mode".into(),
            value: SettingValue::Bool(test_mode),
        }],
    }
}

/// What a streaming run measured.
#[derive(Debug, Default)]
struct Run {
    read: u64,
    reported_lost: u64,
    /// Gaps of the RTL2832 test counter (bytes that do not follow the previous one).
    counter_gaps: u64,
    elapsed: Duration,
}

/// Reads for `duration`, checking the test-mode counter when `counter` is set.
fn stream_for(reader: &mut dyn StreamReader, duration: Duration, counter: bool) -> Run {
    let mut buffer = vec![Cu8::default(); 32_768];
    let start = Instant::now();
    let mut run = Run::default();
    let mut previous: Option<u8> = None;
    while start.elapsed() < duration {
        match reader.read(SampleBuffer::from(&mut buffer[..]), Duration::from_secs(1)) {
            Ok(info) => {
                run.read += info.samples as u64;
                run.reported_lost += info.samples_lost.unwrap_or(0);
                if counter {
                    for sample in &buffer[..info.samples] {
                        for byte in [sample.i, sample.q] {
                            if previous.is_some_and(|p| p.wrapping_add(1) != byte) {
                                run.counter_gaps += 1;
                            }
                            previous = Some(byte);
                        }
                    }
                }
            }
            Err(StreamError::Timeout) => {}
            Err(error) => panic!("stream ended: {error}"),
        }
    }
    run.elapsed = start.elapsed();
    run
}

#[test]
#[ignore = "hardware: rtlsdr"]
fn hw_rtlsdr_contract_suite() {
    let descriptor = unit();
    let report = run_contract_suite(&ContractTarget::new(
        "rtlsdr (real unit)",
        entry(),
        &descriptor,
    ));
    println!("{report}");
    assert!(report.passed(), "{report}");
}

#[test]
#[ignore = "hardware: rtlsdr"]
fn hw_rtlsdr_identification() {
    let device = open();
    let descriptor = device.descriptor();
    println!("descriptor: {descriptor:?}");
    let caps = device.capabilities();
    println!("frequencies: {:?}", caps.frequencies);
    println!("sample rates: {:?}", caps.sample_rates);
    println!("bandwidths: {:?}", caps.bandwidths);
    println!("gains: {:?}", caps.gain.overall);
    println!("agc modes: {:?}", caps.agc_modes);
    println!("bias-T: {:?}", caps.bias_tee);
    println!("device settings: {:?}", caps.device_settings);
    assert_eq!(descriptor.driver, DriverId::RtlSdr);
    assert!(!descriptor.simulated);
    assert!(
        descriptor.model.contains("RTL2832U"),
        "{}",
        descriptor.model
    );
    assert!(matches!(caps.sample_rates, ValueSet::Ranges(ref r) if r.len() == 2));
    assert!(caps.has_bias_tee());
    let status = device.status();
    println!("status: {status:?}");
    let forced = matches!(
        &caps.bias_tee,
        swr_sdr_hal::contract::BiasTeeSupport::Supported { limitations, .. }
            if limitations.iter().any(|l| l.starts_with("Forced on"))
    );
    assert_eq!(status.bias_tee.map(|b| b.enabled), Some(forced));
}

#[test]
#[ignore = "hardware: rtlsdr"]
fn hw_rtlsdr_streaming_at_each_rate() {
    let mut device = open();
    for rate in RATES {
        let applied = device
            .configure(&settings(device.as_ref(), rate, true))
            .expect("configure");
        let mut reader = device.start_stream().expect("start");
        let run = stream_for(reader.as_mut(), RUN, true);
        drop(reader);
        device.stop_stream().expect("stop");
        let nominal = applied.sample_rate.0 as f64 * run.elapsed.as_secs_f64();
        let driver_loss = device
            .status()
            .sample_loss
            .into_iter()
            .find(|c| c.origin == LossOrigin::DetectedByDriver)
            .and_then(|c| c.samples)
            .unwrap_or(0);
        println!(
            "rate {rate} (applied {}): read {} of {:.0} nominal ({:.1} %), counter gaps {}, reported lost {}, driver loss total {driver_loss}",
            applied.sample_rate.0,
            run.read,
            nominal,
            100.0 * run.read as f64 / nominal,
            run.counter_gaps,
            run.reported_lost,
        );
        if rate <= STABLE_RATE {
            assert!(
                run.read as f64 >= 0.9 * nominal,
                "rate {rate}: {} of {nominal:.0} samples",
                run.read
            );
        }
    }
}

#[test]
#[ignore = "hardware: rtlsdr"]
fn hw_rtlsdr_each_gain_and_agc_mode_while_streaming() {
    let mut device = open();
    device
        .configure(&settings(device.as_ref(), 2_400_000, false))
        .expect("configure");
    let mut reader = device.start_stream().expect("start");
    let gains = match device.capabilities().gain.overall.clone() {
        Some(ValueSet::List(values)) => values,
        other => {
            println!("no gain table: {other:?}");
            Vec::new()
        }
    };
    for db in gains {
        assert_eq!(
            device.set_gain(&GainMode::Overall(db)),
            Ok(GainMode::Overall(db))
        );
        let run = stream_for(reader.as_mut(), Duration::from_millis(100), false);
        assert!(run.read > 0, "no samples at {db:?}");
    }
    for mode in device.capabilities().agc_modes.clone() {
        let agc = AgcSetting::Mode(mode);
        assert_eq!(device.set_agc(&agc), Ok(agc.clone()));
        assert!(stream_for(reader.as_mut(), Duration::from_millis(200), false).read > 0);
    }
    assert_eq!(device.set_agc(&AgcSetting::Off), Ok(AgcSetting::Off));
}

#[test]
#[ignore = "hardware: rtlsdr, operator unplugs the unit"]
fn hw_rtlsdr_unplug_while_streaming() {
    // The operator may still be plugging the unit in: wait for it, up to 30 s.
    let wait = Instant::now() + Duration::from_secs(30);
    let mut device = loop {
        let found = entry()
            .discover()
            .ok()
            .and_then(|units| units.into_iter().next());
        if let Some(descriptor) = found
            && let Ok(device) = entry().connect(&descriptor)
        {
            break device;
        }
        assert!(Instant::now() < wait, "no unit to open");
        std::thread::sleep(Duration::from_millis(500));
    };
    device
        .configure(&settings(device.as_ref(), 2_400_000, false))
        .expect("configure");
    let mut reader = device.start_stream().expect("start");
    println!("unplug the unit now (60 s)");
    let mut buffer = vec![Cu8::default(); 32_768];
    let deadline = Instant::now() + Duration::from_secs(60);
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

#[test]
#[ignore = "hardware: rtlsdr, starts rtl_test"]
fn hw_rtlsdr_busy_in_another_program() {
    let descriptor = unit();
    let program = std::env::var("SWR_HW_BUSY_RX").unwrap_or_else(|_| "rtl_test".to_owned());
    let mut other = Command::new(&program)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|e| panic!("cannot start {program}: {e}"));
    std::thread::sleep(Duration::from_secs(2));
    let busy = entry().connect(&descriptor).map(|_| ());
    println!("connect while {program} holds the unit: {busy:?}");
    println!("discovery meanwhile: {:?}", entry().discover());
    let _ = other.kill();
    let _ = other.wait();
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(busy, Err(SdrHalError::DeviceBusy));
    assert!(
        entry().connect(&descriptor).is_ok(),
        "free again after the other program ended"
    );
}
