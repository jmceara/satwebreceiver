// SPDX-License-Identifier: GPL-3.0-or-later

//! Level 2 (real hardware): the `rtl_tcp` client driver against a real `rtl_tcp` server with an
//! RTL-SDR dongle (task 281; `docs/hardware/rtl-tcp.md#real-hardware-tests`).
//!
//! Start the server on the host the dongle is plugged into (the Pi 4 test board), listening on its
//! network address, then run on the station:
//!
//! ```text
//! rtl_tcp -a 0.0.0.0 -p 1234                       # on the server host
//! SWR_HW_RTLTCP_HOST=<server address> cargo test -p swr-sdr-hal --test hw_rtltcp -- --ignored hw_ --nocapture --test-threads 1
//! ```
//!
//! `SWR_HW_RTLTCP_PORT` (default 1234) and `SWR_HW_RTLTCP_FREQUENCY` (hertz, default 137.1 MHz)
//! are optional. Nothing switches the Bias-T: the source declares no Bias-T. Every run is recorded
//! in the device document (server version, hosts, network, date, throughput, result).

#![cfg(feature = "driver-rtltcp")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::cast_precision_loss
)]

use std::time::{Duration, Instant};

use swr_sdr_hal::contract::{
    AgcSetting, Cu8, DeviceSettings, GainMode, Hertz, RemoteEndpoint, SampleBuffer, SampleFormat,
    SamplesPerSecond, StreamError,
};
use swr_sdr_hal::testing::{ContractTarget, run_contract_suite};
use swr_sdr_hal::{DriverId, find};

/// Rate of the streaming run.
const RATE: u64 = 2_048_000;
/// Duration of the streaming run.
const RUN: Duration = Duration::from_secs(10);

fn endpoint(id: &str) -> RemoteEndpoint {
    let host = std::env::var("SWR_HW_RTLTCP_HOST").expect("SWR_HW_RTLTCP_HOST names the server");
    let port = std::env::var("SWR_HW_RTLTCP_PORT")
        .ok()
        .map_or(1234, |p| p.parse().expect("SWR_HW_RTLTCP_PORT is a port"));
    RemoteEndpoint::new(id, DriverId::RtlTcp, host, port)
}

fn frequency() -> Hertz {
    Hertz(
        std::env::var("SWR_HW_RTLTCP_FREQUENCY")
            .ok()
            .map_or(137_100_000, |f| f.parse().expect("hertz")),
    )
}

#[test]
#[ignore = "hardware: rtl_tcp server with an RTL-SDR"]
fn hw_rtltcp_contract_suite() {
    let entry = find("rtltcp").unwrap().entry_point().unwrap();
    let target = ContractTarget::remote("rtl_tcp real server", entry, &endpoint("hw-contract"));
    let report = run_contract_suite(&target);
    println!("{report}");
    assert!(report.passed(), "{report}");
}

#[test]
#[ignore = "hardware: rtl_tcp server with an RTL-SDR"]
fn hw_rtltcp_streams_at_2048_ksps() {
    let entry = find("rtltcp").unwrap().entry_point().unwrap();
    let mut device = entry.connect_remote(&endpoint("hw-stream")).unwrap();
    println!("server: {:?}", device.descriptor());
    let caps = device.capabilities().clone();
    let gain = caps
        .gain
        .overall
        .as_ref()
        .and_then(swr_sdr_hal::contract::ValueSet::max)
        .map_or(GainMode::Stages(Vec::new()), GainMode::Overall);
    device
        .configure(&DeviceSettings {
            frequency: frequency(),
            sample_rate: SamplesPerSecond(RATE),
            bandwidth: None,
            gain,
            agc: AgcSetting::Off,
            bias_tee: false,
            format: SampleFormat::Cu8,
            device_settings: Vec::new(),
        })
        .unwrap();
    let mut reader = device.start_stream().unwrap();
    let mut buffer = vec![Cu8::default(); 65_536];
    let mut samples = 0_u64;
    let mut lost = 0_u64;
    let started = Instant::now();
    while started.elapsed() < RUN {
        match reader.read(SampleBuffer::from(&mut buffer[..]), Duration::from_secs(2)) {
            Ok(info) => {
                samples += info.samples as u64;
                lost += info.samples_lost.unwrap_or(0);
            }
            Err(StreamError::Timeout) => {}
            Err(error) => panic!("stream ended: {error:?}"),
        }
    }
    let seconds = started.elapsed().as_secs_f64();
    let rate = samples as f64 / seconds;
    println!(
        "{samples} samples in {seconds:.2} s: {rate:.0} S/s ({:.1} Mbit/s), {lost} lost in the station's ring",
        rate * 16.0 / 1e6
    );
    println!("status: {:?}", device.status().sample_loss);
    device.disconnect().unwrap();
    assert!(rate >= RATE as f64 * 0.9, "{rate:.0} S/s");
}
