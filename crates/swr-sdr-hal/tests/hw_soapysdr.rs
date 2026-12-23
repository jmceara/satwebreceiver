// SPDX-License-Identifier: GPL-3.0-or-later

//! Level 2 (real hardware): the `SoapySDR` driver on a unit reached through a `SoapySDR` module
//! (task 161; docs/hardware/soapysdr.md#tests).
//!
//! Run on the machine the receiver is plugged into, with `SoapySDR` and the module of the receiver
//! installed:
//!
//! ```text
//! cargo test -p swr-sdr-hal --features driver-soapysdr --test hw_soapysdr -- --ignored hw_ --nocapture --test-threads 1
//! ```
//!
//! `SWR_HW_DEVICE` is the serial of the unit when more than one is listed. The Bias-T stays off
//! except in the contract suite, which switches it on for a moment when the module reports one:
//! disconnect from the antenna port anything that must not be powered.
//!
//! The same tests run without a receiver over the synthetic module of `tests/soapysdr_module`,
//! which exercises the library itself; such a run says nothing about any receiver.

#![cfg(feature = "driver-soapysdr")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::cast_precision_loss
)]

use std::time::{Duration, Instant};

use swr_sdr_hal::contract::{
    AgcSetting, Cf32, Cs16, Cu8, Device, DeviceDescriptor, DeviceSettings, GainMode, SampleBuffer,
    SampleFormat, StreamError, StreamReader, ValueSet,
};
use swr_sdr_hal::testing::{ContractTarget, run_contract_suite};
use swr_sdr_hal::{DriverEntryPoint, DriverId, SdrHalError, find};

/// Duration of each streaming run, after the first samples.
const RUN: Duration = Duration::from_secs(5);

fn entry() -> DriverEntryPoint {
    find(DriverId::SoapySdr.as_str())
        .and_then(|d| d.entry_point())
        .expect("the soapysdr driver is compiled in")
}

/// The unit under test: `SWR_HW_DEVICE`, or the first unit Discovery reports.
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
        .expect("a unit with an installed SoapySDR module is connected")
}

/// Settings every unit accepts: its lowest frequency, highest rate and lowest gain.
fn settings(device: &dyn Device, format: SampleFormat) -> DeviceSettings {
    let caps = device.capabilities();
    DeviceSettings {
        frequency: caps.frequencies.min().expect("a frequency range"),
        sample_rate: caps.sample_rates.max().expect("a sample rate"),
        bandwidth: None,
        gain: caps
            .gain
            .overall
            .as_ref()
            .and_then(ValueSet::min)
            .map_or(GainMode::Stages(Vec::new()), GainMode::Overall),
        agc: AgcSetting::Off,
        bias_tee: false,
        format,
        device_settings: Vec::new(),
    }
}

/// Reads for `duration`; returns the samples read, the discontinuities and the time.
fn stream_for(reader: &mut dyn StreamReader, duration: Duration) -> (u64, u64, Duration) {
    let mut bytes = vec![Cu8::default(); 65_536];
    let mut ints = vec![Cs16::default(); 65_536];
    let mut floats = vec![Cf32::default(); 65_536];
    let (mut read, mut gaps) = (0u64, 0u64);
    let mut start = None;
    let limit = Instant::now() + duration + Duration::from_secs(10);
    loop {
        let buffer = match reader.format() {
            SampleFormat::Cu8 => SampleBuffer::from(&mut bytes[..]),
            SampleFormat::Cs16 => SampleBuffer::from(&mut ints[..]),
            SampleFormat::Cf32 => SampleBuffer::from(&mut floats[..]),
        };
        match reader.read(buffer, Duration::from_secs(1)) {
            // The first read only starts the clock: a unit may take long to start.
            Ok(_) if start.is_none() => start = Some(Instant::now()),
            Ok(info) => {
                read += info.samples as u64;
                gaps += u64::from(info.discontinuity);
            }
            Err(StreamError::Timeout) => {}
            Err(error) => panic!("stream ended: {error}"),
        }
        let elapsed = start.map_or(Duration::ZERO, |s| s.elapsed());
        if elapsed >= duration {
            return (read, gaps, elapsed);
        }
        assert!(Instant::now() < limit, "the unit gave no samples");
    }
}

#[test]
#[ignore = "hardware: soapysdr"]
fn hw_soapysdr_contract_suite() {
    let report = run_contract_suite(&ContractTarget::new("soapysdr (module)", entry(), &unit()));
    println!("{report}");
    assert!(report.passed(), "{report}");
}

#[test]
#[ignore = "hardware: soapysdr"]
fn hw_soapysdr_capabilities_and_exclusive_opening() {
    let unit = unit();
    let device = entry().connect(&unit).expect("connect");
    println!("{:#?}", device.capabilities());
    assert_eq!(
        entry().connect(&unit).err(),
        Some(SdrHalError::DeviceBusy),
        "a unit is opened once"
    );
    drop(device);
    drop(entry().connect(&unit).expect("the unit was released"));
}

#[test]
#[ignore = "hardware: soapysdr"]
fn hw_soapysdr_streams_every_format_at_its_rate() {
    let mut device = entry().connect(&unit()).expect("connect");
    let formats: Vec<_> = device
        .capabilities()
        .formats
        .iter()
        .map(|f| f.format)
        .collect();
    for format in formats {
        let wanted = settings(device.as_ref(), format);
        let applied = device.configure(&wanted).expect("configure");
        let mut reader = device.start_stream().expect("start");
        let (read, gaps, time) = stream_for(reader.as_mut(), RUN);
        device.stop_stream().expect("stop");
        let measured = read as f64 / time.as_secs_f64();
        println!(
            "{format:?}: {measured:.0} S/s for {} S/s, {gaps} discontinuities, {:?}",
            applied.sample_rate.0,
            device.status().sample_loss
        );
        let wanted = applied.sample_rate.0 as f64;
        assert!(
            (measured - wanted).abs() < wanted * 0.05,
            "the unit streams at its rate"
        );
    }
}
