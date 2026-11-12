// SPDX-License-Identifier: GPL-3.0-or-later

//! Level 2 (real hardware): an IQ recording of the GOES HRIT band with an Airspy Mini
//! (docs/modules/swr-dsp.md#iq-recording). Run on the machine the unit is plugged into, with the
//! antenna of the station:
//!
//! ```text
//! SWR_HW_SECONDS=60 SWR_HW_DIR=<directory> cargo test -p satwebreceiver --features driver-airspy --test hw_recording -- --ignored hw_ --nocapture
//! ```
//!
//! `SWR_HW_DEVICE` selects the unit by serial; `SWR_HW_SECONDS` is the duration (default 60);
//! `SWR_HW_DIR` keeps the recording (default: a directory under the target directory). The
//! recording is checked complete, without loss, at 3 MS/s `ci16_le`; its path, size and hash are
//! printed and recorded in the Execution log of the task and in `docs/hardware/airspy.md`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout
)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use swr_core::{EventBus, SampleFormat, ThreadManager};
use swr_device::{
    ConnectionError, ConnectionManager, ConnectionSettings, ConsumerClass, DeviceManager,
    DiscoverySettings, DriverSource, SubscriberSpec,
};
use swr_dsp::recording::{RecordingInfo, RecordingLimits, RecordingState, Recordings};
use swr_sdr_hal::contract::{AgcSetting, DeviceSettings, GainMode, Hertz, SamplesPerSecond};

#[test]
#[ignore = "hardware: airspy mini receiving the goes hrit band"]
fn hw_recording_of_the_goes_hrit_band_is_complete_and_lossless() {
    let wanted = std::env::var("SWR_HW_DEVICE").ok();
    let seconds = std::env::var("SWR_HW_SECONDS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(60);
    let dir = std::env::var("SWR_HW_DIR").map_or_else(
        |_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("hw-recording"),
        PathBuf::from,
    );
    let devices = DeviceManager::new(
        DriverSource::registry(),
        DiscoverySettings::default(),
        EventBus::new(),
    );
    devices.scan_now();
    let entry = devices
        .list()
        .devices
        .iter()
        .find(|e| {
            !e.descriptor.simulated
                && wanted
                    .as_deref()
                    .is_none_or(|serial| e.descriptor.serial.as_deref() == Some(serial))
        })
        .cloned()
        .expect("no real receiver found: plug it in, or set SWR_HW_DEVICE to its serial");
    let id = entry.id.clone();
    println!("device {id}: {:?}", entry.descriptor);
    let connections = ConnectionManager::new(devices, ConnectionSettings::default(), None);
    connections.connect(&id).unwrap();
    connections
        .configure(
            &id,
            &DeviceSettings {
                frequency: Hertz(1_694_100_000),
                sample_rate: SamplesPerSecond(3_000_000),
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
    let source = connections.clone();
    let hardware = format!(
        "{} {}",
        entry.descriptor.manufacturer, entry.descriptor.model
    );
    let recordings = Recordings::new(
        dir.clone(),
        RecordingLimits {
            max_duration: Duration::from_secs(seconds + 5),
            ..RecordingLimits::default()
        },
        Arc::new(move |device: &str| {
            let id = swr_device::DeviceId::parse(device).unwrap();
            let receiver = source
                .subscribe(
                    &id,
                    &SubscriberSpec::new("recorder", ConsumerClass::Recording, 64),
                )
                .map_err(|e| Box::new(swr_core::Error::from(e)))?;
            match source.start_stream(&id) {
                Ok(()) | Err(ConnectionError::StreamBusy) => {}
                Err(e) => return Err(Box::new(swr_core::Error::from(e))),
            }
            Ok((
                receiver,
                RecordingInfo {
                    device: device.to_owned(),
                    hardware: hardware.clone(),
                    gain: BTreeMap::new(),
                    bias_tee: Some(false),
                },
            ))
        }),
        Arc::new(|_: &Path| None),
        ThreadManager::new(),
        "SatWebReceiver hardware test".to_owned(),
    );
    let started = recordings.start(id.as_str(), None).unwrap();
    std::thread::sleep(Duration::from_secs(seconds));
    let summary = recordings.stop(&started.id).unwrap();
    println!("{summary:#?} in {}", dir.display());
    println!("acquisition: {:#?}", connections.acquisition(&id));
    connections.shutdown(Duration::from_secs(10));
    assert_eq!(summary.state, RecordingState::Complete);
    assert_eq!(summary.datatype.as_deref(), Some("ci16_le"));
    assert_eq!(summary.losses, 0, "the recording lost samples");
    assert!(summary.samples >= 3_000_000 * seconds * 99 / 100);
}
