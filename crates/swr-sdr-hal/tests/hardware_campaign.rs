// SPDX-License-Identifier: GPL-3.0-or-later

//! Level 2 (real hardware): the common campaign of the SDR-HAL on every priority device
//! (task 045; docs/development/testing.md#hardware-campaign). It runs the contract suite and the
//! measurements of `swr_sdr_hal::testing::campaign` on one connected unit and writes the dated
//! result file. Never part of the default `cargo test`: each test is `#[ignore]`d and exists only
//! when its driver feature is compiled in.
//!
//! ```text
//! cargo test --release -p swr-sdr-hal --features driver-airspy,driver-rtlsdr --test hardware_campaign -- --ignored hw_ --nocapture --test-threads 1
//! ```
//!
//! Environment (all optional):
//!
//! | Variable | Meaning |
//! |---|---|
//! | `SWR_HW_DEVICE` | serial of the unit when several are connected |
//! | `SWR_HW_HOST` | label of this machine in the result (default `unnamed`) |
//! | `SWR_HW_LIBRARY`, `SWR_HW_FIRMWARE` | library version and firmware, as the operator reads them |
//! | `SWR_HW_RUN_SECONDS` | duration of each streaming run (default 10) |
//! | `SWR_HW_RATES` | comma-separated sample rates to stream (default: from the capabilities) |
//! | `SWR_HW_CENTER` | center frequency in Hz (default 137 100 000) |
//! | `SWR_HW_CYCLES` | connect and disconnect cycles (default 5) |
//! | `SWR_HW_BIAS_TEE` | `1` allows the Bias-T to be switched on (antenna port open or meant to be powered) |
//! | `SWR_HW_UNPLUG_CMD`, `SWR_HW_REPLUG_CMD` | shell commands that unplug and replug the unit |
//! | `SWR_HW_NOTES` | one note recorded in the result (antenna state) |
//! | `SWR_HW_RESULTS_DIR` | where the result file goes (default `docs/hardware/results`) |

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    dead_code
)]

use std::path::PathBuf;
use std::time::Duration;

use swr_sdr_hal::contract::{DeviceDescriptor, Hertz};
use swr_sdr_hal::testing::campaign::{CampaignConfig, HostInfo, UnplugHooks, run_campaign};
use swr_sdr_hal::{DriverId, find};

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn config() -> CampaignConfig {
    let host = HostInfo::detect(&env("SWR_HW_HOST").unwrap_or_else(|| "unnamed".to_owned()));
    let mut config = CampaignConfig::new(host);
    if let Some(seconds) = env("SWR_HW_RUN_SECONDS") {
        config.run = Duration::from_secs(seconds.parse().expect("SWR_HW_RUN_SECONDS is a number"));
    }
    if let Some(rates) = env("SWR_HW_RATES") {
        config.rates = Some(
            rates
                .split(',')
                .map(|r| r.trim().parse().expect("SWR_HW_RATES lists numbers"))
                .collect(),
        );
    }
    if let Some(center) = env("SWR_HW_CENTER") {
        config.center = Hertz(center.parse().expect("SWR_HW_CENTER is a number"));
    }
    if let Some(cycles) = env("SWR_HW_CYCLES") {
        config.cycles = cycles.parse().expect("SWR_HW_CYCLES is a number");
    }
    config.bias_tee = env("SWR_HW_BIAS_TEE").as_deref() == Some("1");
    if let (Some(unplug), Some(replug)) = (env("SWR_HW_UNPLUG_CMD"), env("SWR_HW_REPLUG_CMD")) {
        config.unplug = Some(UnplugHooks { unplug, replug });
    }
    config.library = env("SWR_HW_LIBRARY");
    config.firmware = env("SWR_HW_FIRMWARE");
    config.notes.extend(env("SWR_HW_NOTES"));
    config
}

fn results_dir() -> PathBuf {
    env("SWR_HW_RESULTS_DIR").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/hardware/results"),
        PathBuf::from,
    )
}

/// The unit under test: `SWR_HW_DEVICE`, or the only unit Discovery reports.
fn unit(driver: DriverId) -> (swr_sdr_hal::DriverEntryPoint, DeviceDescriptor) {
    let entry = find(driver.as_str())
        .and_then(|d| d.entry_point())
        .expect("the driver is compiled in");
    let units = entry.discover().expect("discovery");
    for unit in &units {
        println!("discovered: {unit:?}");
    }
    let wanted = env("SWR_HW_DEVICE");
    let unit = units
        .into_iter()
        .find(|u| {
            wanted.as_deref().is_none_or(|w| {
                u.serial
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case(w))
            })
        })
        .expect("a unit is connected (set SWR_HW_DEVICE when there are several)");
    (entry, unit)
}

/// Runs the campaign, writes the result file and prints the Markdown record.
fn campaign(driver: DriverId) {
    let (entry, descriptor) = unit(driver);
    let report = run_campaign(entry, &descriptor, &config());
    let path = report.write_json(&results_dir()).expect("result file");
    println!("{}", report.to_markdown());
    println!("result file: {}", path.display());
    println!("lossless: {:?}", report.lossless_rates());
    let failures = report.failures();
    assert!(failures.is_empty(), "campaign failed: {failures:#?}");
}

#[cfg(feature = "driver-airspy")]
#[test]
#[ignore = "hardware: airspy"]
fn hw_campaign_airspy() {
    campaign(DriverId::Airspy);
}

#[cfg(feature = "driver-rtlsdr")]
#[test]
#[ignore = "hardware: rtlsdr"]
fn hw_campaign_rtlsdr() {
    campaign(DriverId::RtlSdr);
}

#[cfg(feature = "driver-soapysdr")]
#[test]
#[ignore = "hardware: soapysdr"]
fn hw_campaign_soapysdr() {
    campaign(DriverId::SoapySdr);
}
