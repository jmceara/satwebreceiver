// SPDX-License-Identifier: GPL-3.0-or-later

//! Level 2 (real hardware): sustained acquisition on an Airspy Mini at the GOES HRIT sample rate
//! (3 MS/s, `cs16`) with the loss counters recorded (docs/modules/swr-device.md#acquisition).
//!
//! Run on the machine the receiver is plugged into (an antenna is not needed: the counters, not
//! the signal, are measured):
//!
//! ```text
//! SWR_HW_DEVICE=<serial> SWR_HW_SECONDS=600 cargo test -p swr-device --features swr-sdr-hal/driver-airspy --test hw_acquisition -- --ignored hw_ --nocapture
//! ```
//!
//! `SWR_HW_DEVICE` is the serial of the unit when more than one is connected; `SWR_HW_SECONDS`
//! the duration (default 600); `SWR_HW_RATE` another sample rate the unit lists. A consumer reads
//! every block, as the pipeline would. The test prints the counters every 10 s and at the end;
//! they are recorded in the Execution log of the task and in `docs/hardware/airspy.md`. It fails
//! when the acquired sample count is below 99 % of the nominal one or when any loss is counted.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::cast_precision_loss,
    clippy::too_many_lines
)]

use std::path::Path;
use std::time::{Duration, Instant};

use swr_core::{EventBus, Parameter, PerformanceProfile, Platform, ProfileOverrides, SampleFormat};
use swr_device::{
    AcquisitionSettings, ConnectionManager, ConnectionSettings, ConsumerClass, DeviceManager,
    DiscoverySettings, DriverSource, SubscriberSpec,
};
use swr_sdr_hal::contract::{AgcSetting, DeviceSettings, GainMode, Hertz, SamplesPerSecond};

#[test]
#[ignore = "hardware: airspy mini at the goes hrit sample rate"]
fn hw_acquisition_sustains_the_goes_hrit_rate_without_loss() {
    let wanted = std::env::var("SWR_HW_DEVICE").ok();
    let seconds = std::env::var("SWR_HW_SECONDS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(600);
    let rate = std::env::var("SWR_HW_RATE")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(3_000_000);
    let devices = DeviceManager::new(
        DriverSource::registry(),
        DiscoverySettings::default(),
        EventBus::new(),
    );
    devices.scan_now();
    let list = devices.list();
    let entry = list
        .devices
        .iter()
        .find(|e| {
            !e.descriptor.simulated
                && wanted
                    .as_deref()
                    .is_none_or(|serial| e.descriptor.serial.as_deref() == Some(serial))
        })
        .expect("no real receiver found: plug it in, or set SWR_HW_DEVICE to its serial");
    let id = entry.id.clone();
    println!("device {id}: {:?}", entry.descriptor);

    // The sizes of the profile of this machine, as the application would use them.
    let platform = Platform::detect(Path::new("."), &ProfileOverrides::default());
    let profile: &PerformanceProfile = platform.profile();
    println!(
        "profile {}: block {} samples, pool {} blocks",
        profile.id().name(),
        profile.count(Parameter::BlockSizeSamples),
        profile.count(Parameter::PoolBlockCount)
    );
    let settings = ConnectionSettings {
        acquisition: AcquisitionSettings::from_profile(profile),
        ..ConnectionSettings::default()
    };
    let manager = ConnectionManager::new(devices, settings, None);
    manager.connect(&id).unwrap();
    manager
        .configure(
            &id,
            &DeviceSettings {
                frequency: Hertz(1_694_100_000),
                sample_rate: SamplesPerSecond(rate),
                bandwidth: None,
                // The Airspy family has no overall gain: a mid-table preset.
                gain: GainMode::Preset {
                    name: "linearity".to_owned(),
                    index: 10,
                },
                agc: AgcSetting::Off,
                bias_tee: false,
                format: SampleFormat::Cs16,
                device_settings: Vec::new(),
            },
        )
        .unwrap();
    let mut consumer = manager
        .subscribe(
            &id,
            &SubscriberSpec::new(
                "pipeline",
                ConsumerClass::Processing,
                profile.count(Parameter::ProcessingQueueCapacity),
            ),
        )
        .unwrap();
    manager.start_stream(&id).unwrap();
    let start = Instant::now();
    let mut next_report = Duration::from_secs(10);
    let mut samples = 0u64;
    let mut lost_blocks = 0u64;
    while start.elapsed() < Duration::from_secs(seconds) {
        if let Ok(received) = consumer.pop_timeout(Duration::from_millis(200)) {
            samples += received.item.len() as u64;
            lost_blocks += received.lost;
        }
        if start.elapsed() >= next_report {
            next_report += Duration::from_secs(10);
            let status = manager.acquisition(&id).unwrap();
            println!(
                "{:>5} s: consumer {samples} samples, {lost_blocks} blocks lost; {:?}; pool {:?}",
                start.elapsed().as_secs(),
                status.stream,
                status.pool
            );
        }
    }
    let elapsed = start.elapsed().as_secs_f64();
    let status = manager.acquisition(&id).unwrap();
    println!("final: {status:#?}");
    manager.shutdown(Duration::from_secs(10));
    let nominal = rate as f64 * elapsed;
    println!(
        "acquired {} of {nominal:.0} nominal samples ({:.3} %) in {elapsed:.1} s",
        status.stream.samples,
        100.0 * status.stream.samples as f64 / nominal
    );
    assert!(status.stream.samples as f64 >= 0.99 * nominal);
    assert_eq!(status.stream.total_lost(), 0, "{:?}", status.stream);
    assert_eq!(lost_blocks, 0, "the consumer lost blocks");
}
