// SPDX-License-Identifier: GPL-3.0-or-later

//! Level 2 (real hardware): the `SpyServer` client driver against a real Airspy `SpyServer` with an
//! RTL-SDR or an Airspy (task 282; `docs/hardware/spyserver.md#real-hardware-tests`).
//!
//! Start `spyserver` on the host the receiver is plugged into (the Pi 3 or Pi 4 test board), then
//! run on the station:
//!
//! ```text
//! SWR_HW_SPYSERVER_HOST=<server address> cargo test -p swr-sdr-hal --test hw_spyserver -- --ignored hw_ --nocapture --test-threads 1
//! ```
//!
//! `SWR_HW_SPYSERVER_PORT` (default 5555) and `SWR_HW_SPYSERVER_FREQUENCY` (hertz, default
//! 137.1 MHz) are optional. `hw_spyserver_second_client_is_read_only` needs another client (SDR#
//! or SDR++) connected first and controlling the receiver; it prints whether control is handed
//! over when that client leaves. Every run is recorded in the device document (server version,
//! hosts, network, date, throughput per decimation, result).

#![cfg(feature = "driver-spyserver")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::cast_precision_loss
)]

use std::time::{Duration, Instant};

use swr_sdr_hal::contract::{
    AgcSetting, Cs16, Cu8, DeviceSettings, GainMode, Hertz, RemoteEndpoint, SampleBuffer,
    SampleFormat, ValueSet,
};
use swr_sdr_hal::testing::{ContractTarget, run_contract_suite};
use swr_sdr_hal::{DriverId, find};

/// Duration of each streaming run.
const RUN: Duration = Duration::from_secs(10);

fn endpoint(id: &str) -> RemoteEndpoint {
    let host =
        std::env::var("SWR_HW_SPYSERVER_HOST").expect("SWR_HW_SPYSERVER_HOST names the server");
    let port = std::env::var("SWR_HW_SPYSERVER_PORT")
        .ok()
        .map_or(5555, |p| {
            p.parse().expect("SWR_HW_SPYSERVER_PORT is a port")
        });
    RemoteEndpoint::new(id, DriverId::SpyServer, host, port)
}

fn frequency() -> Hertz {
    Hertz(
        std::env::var("SWR_HW_SPYSERVER_FREQUENCY")
            .ok()
            .map_or(137_100_000, |f| f.parse().expect("hertz")),
    )
}

#[test]
#[ignore = "hardware: SpyServer with a receiver"]
fn hw_spyserver_contract_suite() {
    let entry = find("spyserver").unwrap().entry_point().unwrap();
    let target = ContractTarget::remote("SpyServer real server", entry, &endpoint("hw-contract"));
    let report = run_contract_suite(&target);
    println!("{report}");
    assert!(report.passed(), "{report}");
}

#[test]
#[ignore = "hardware: SpyServer with a receiver"]
fn hw_spyserver_throughput_per_decimation() {
    let entry = find("spyserver").unwrap().entry_point().unwrap();
    let mut device = entry.connect_remote(&endpoint("hw-stream")).unwrap();
    println!("server: {:?}", device.descriptor());
    let caps = device.capabilities().clone();
    let ValueSet::List(rates) = caps.sample_rates.clone() else {
        panic!("a list of rates")
    };
    // A server with `force_8bit = 1` offers `cu8` only: read in the format it offers.
    let eight_bit = !caps.formats.iter().any(|f| f.format == SampleFormat::Cs16);
    let format = if eight_bit {
        SampleFormat::Cu8
    } else {
        SampleFormat::Cs16
    };
    let mut out = vec![Cs16::default(); 65_536];
    let mut out8 = vec![Cu8::default(); 65_536];
    for rate in rates.iter().rev().take(4) {
        device
            .configure(&DeviceSettings {
                frequency: frequency(),
                sample_rate: *rate,
                bandwidth: None,
                gain: GainMode::Stages(Vec::new()),
                agc: AgcSetting::Off,
                bias_tee: false,
                format,
                device_settings: Vec::new(),
            })
            .unwrap();
        let mut reader = device.start_stream().unwrap();
        let started = Instant::now();
        let mut samples = 0_u64;
        let mut lost = 0_u64;
        while started.elapsed() < RUN {
            let buffer = if eight_bit {
                SampleBuffer::from(&mut out8[..])
            } else {
                SampleBuffer::from(&mut out[..])
            };
            if let Ok(info) = reader.read(buffer, Duration::from_secs(2)) {
                samples += info.samples as u64;
                lost += info.samples_lost.unwrap_or(0);
            }
        }
        let seconds = started.elapsed().as_secs_f64();
        let status = device.status();
        println!(
            "rate {} S/s: {:.0} S/s received, {:.1} Mbit/s, {lost} samples lost, server gaps {:?}",
            rate.0,
            samples as f64 / seconds,
            samples as f64 * if eight_bit { 16.0 } else { 32.0 } / seconds / 1e6,
            status.sample_loss[0],
        );
        device.stop_stream().unwrap();
        drop(reader);
        assert!(samples as f64 / seconds > rate.0 as f64 * 0.9, "{}", rate.0);
    }
}

#[test]
#[ignore = "hardware: SpyServer controlled by another client"]
fn hw_spyserver_second_client_is_read_only() {
    let entry = find("spyserver").unwrap().entry_point().unwrap();
    let mut device = entry.connect_remote(&endpoint("hw-read-only")).unwrap();
    let status = device.status();
    println!(
        "read-only: {}, applied: {:?}",
        status.read_only, status.applied
    );
    assert!(status.read_only, "another client must control the receiver");
    assert_eq!(
        device.set_frequency(frequency()).unwrap_err().code(),
        "sdr.read_only"
    );
    println!("close the controlling client now; waiting 60 s for a hand-over");
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(60) && device.status().read_only {
        std::thread::sleep(Duration::from_millis(200));
    }
    println!("control handed over: {}", !device.status().read_only);
}
