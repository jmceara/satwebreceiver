// SPDX-License-Identifier: GPL-3.0-or-later

//! End to end, with the simulated driver: a recording of a device through the acquisition stage
//! holds exactly the samples another consumer of the same device received, in the native format,
//! with its metadata (docs/modules/swr-dsp.md#iq-recording). No hardware.

#![allow(clippy::unwrap_used, clippy::panic, clippy::too_many_lines)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;
use swr_core::{EventBus, IqBlock, SampleFormat, ThreadManager};
use swr_device::{
    ConnectionError, ConnectionManager, ConnectionSettings, ConsumerClass, DeviceId, DeviceManager,
    DiscoverySettings, DriverSource, SubscriberSpec,
};
use swr_dsp::recording::{RecordingInfo, RecordingLimits, RecordingState, Recordings};
use swr_sdr_hal::contract::{AgcSetting, DeviceSettings, GainMode, Hertz, SamplesPerSecond};
use swr_sdr_hal::simulated::{self, Pacing, Profile, SimulatedUnit};

fn directory() -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("app-recording");
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// The bytes of a `cu8` block, as the recording stores them.
fn bytes_of(block: &IqBlock) -> Vec<u8> {
    let IqBlock::Cu8(block) = block else {
        panic!("the simulated unit streams cu8");
    };
    block
        .read()
        .samples()
        .iter()
        .flat_map(|s| [s.i, s.q])
        .collect()
}

#[test]
fn a_recording_holds_exactly_the_samples_of_the_acquisition() {
    let installed = simulated::install(SimulatedUnit {
        pacing: Pacing::RealTime,
        ..SimulatedUnit::new("app-rec", Profile::Minimal)
    })
    .unwrap();
    let id = DeviceId::parse("simulated:sn:SIM-app-rec").unwrap();
    let devices = DeviceManager::new(
        DriverSource::registry(),
        DiscoverySettings {
            simulated_devices_enabled: true,
            ..DiscoverySettings::default()
        },
        EventBus::new(),
    );
    devices.scan_now();
    let connections = ConnectionManager::new(devices, ConnectionSettings::default(), None);
    connections.connect(&id).unwrap();
    connections
        .configure(
            &id,
            &DeviceSettings {
                frequency: Hertz(1_694_100_000),
                sample_rate: SamplesPerSecond(250_000),
                bandwidth: None,
                gain: GainMode::Stages(Vec::new()),
                agc: AgcSetting::Off,
                bias_tee: false,
                format: SampleFormat::Cu8,
                device_settings: Vec::new(),
            },
        )
        .ok();
    // A reference consumer with room for the whole test.
    let mut reference = connections
        .subscribe(
            &id,
            &SubscriberSpec::new("reference", ConsumerClass::Processing, 1024),
        )
        .unwrap();

    let source = connections.clone();
    let dir = directory();
    let recordings = Recordings::new(
        dir.clone(),
        RecordingLimits::default(),
        Arc::new(move |device: &str| {
            let id = DeviceId::parse(device).unwrap();
            let receiver = source
                .subscribe(
                    &id,
                    &SubscriberSpec::new("recorder", ConsumerClass::Recording, 256),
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
                    hardware: "Simulated".to_owned(),
                    gain: BTreeMap::new(),
                    bias_tee: None,
                },
            ))
        }),
        Arc::new(|_: &Path| None),
        ThreadManager::new(),
        "SatWebReceiver test".to_owned(),
    );
    let started = recordings.start(id.as_str(), None).unwrap();
    // Wait for the samples, not for a time: a loaded machine starts the stream late, and the
    // writer (low priority) can wait for minutes on a machine kept fully busy.
    let deadline = Instant::now() + Duration::from_secs(300);
    loop {
        let running = recordings.list().unwrap();
        if running
            .iter()
            .any(|r| r.id == started.id && r.samples > 100_000)
        {
            break;
        }
        assert!(Instant::now() < deadline, "the recording never progressed");
        std::thread::sleep(Duration::from_millis(20));
    }
    // `stop` waits a bounded time for the writer; a machine kept fully busy can take longer, so
    // wait for the recording to be finished on disk.
    recordings.stop(&started.id).unwrap();
    let deadline = Instant::now() + Duration::from_secs(300);
    let summary = loop {
        let found = recordings
            .list()
            .unwrap()
            .into_iter()
            .find(|r| r.id == started.id)
            .unwrap();
        if found.state != RecordingState::Incomplete {
            break found;
        }
        assert!(
            Instant::now() < deadline,
            "the recording never completed: {found:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(summary.state, RecordingState::Complete, "{summary:?}");
    assert_eq!(summary.losses, 0);
    assert!(summary.samples > 100_000, "{}", summary.samples);

    // The reference consumer saw the stream from before the recording started: find the block
    // the recording begins with and compare from there.
    let data = std::fs::read(dir.join(format!("{}.sigmf-data", started.id))).unwrap();
    let mut received = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(300);
    while let Ok(r) = reference.pop_timeout(Duration::from_millis(50)) {
        assert_eq!(r.lost, 0);
        received.push(bytes_of(&r.item));
        assert!(Instant::now() < deadline);
    }
    let first = received
        .iter()
        .position(|block| data.starts_with(block))
        .expect("the recording starts on a block boundary of the stream");
    let expected: Vec<u8> = received[first..].concat();
    assert!(expected.len() >= data.len());
    assert_eq!(&expected[..data.len()], &data[..], "bit-exact");

    let meta: Value = serde_json::from_slice(
        &std::fs::read(dir.join(format!("{}.sigmf-meta", started.id))).unwrap(),
    )
    .unwrap();
    assert_eq!(meta["global"]["core:datatype"], "cu8");
    assert_eq!(meta["global"]["core:sample_rate"], 250_000.0);
    assert_eq!(meta["captures"][0]["core:frequency"], 1_694_100_000.0);
    assert_eq!(meta["global"]["swr:device"], id.as_str());

    connections.shutdown(Duration::from_secs(10));
    simulated::uninstall(installed.descriptor());

    // Played back through the IQ file source (task 065), as fast as possible, the recording gives
    // the same bytes again, through the same acquisition path as a receiver.
    let played = play_back(&dir, &started.id);
    assert_eq!(played, data, "record then play is bit-exact");
}

/// Plays the recording `id` of `dir` with the file source and returns its bytes.
fn play_back(dir: &Path, id: &str) -> Vec<u8> {
    swr_sdr_hal::file::configure(swr_sdr_hal::file::FileSources {
        directories: vec![dir.to_path_buf()],
        raw: Vec::new(),
        metadata: Some(Arc::new(|bytes: &[u8]| {
            swr_dsp::recording::read_metadata(bytes).map(|m| swr_sdr_hal::file::SigmfSummary {
                datatype: m.datatype,
                sample_rate: m.sample_rate,
                frequency_hz: m.frequency_hz,
                losses: m.losses,
            })
        })),
    });
    let devices = DeviceManager::new(
        DriverSource::registry(),
        DiscoverySettings::default(),
        EventBus::new(),
    );
    devices.scan_now();
    let device = DeviceId::parse(&format!("file:sn:{id}")).unwrap();
    let manager = ConnectionManager::new(devices, ConnectionSettings::default(), None);
    manager.connect(&device).unwrap();
    let caps = manager.capabilities(&device).unwrap();
    let rate = match &caps.sample_rates {
        swr_sdr_hal::contract::ValueSet::List(rates) => rates[0],
        other @ swr_sdr_hal::contract::ValueSet::Ranges(_) => panic!("{other:?}"),
    };
    assert_eq!(rate, SamplesPerSecond(250_000));
    manager
        .configure(
            &device,
            &DeviceSettings {
                frequency: Hertz(1_694_100_000),
                sample_rate: rate,
                bandwidth: None,
                gain: GainMode::Stages(Vec::new()),
                agc: AgcSetting::Off,
                bias_tee: false,
                format: SampleFormat::Cu8,
                device_settings: vec![swr_sdr_hal::contract::DeviceSetting {
                    key: swr_sdr_hal::file::PACING_KEY.to_owned(),
                    value: swr_sdr_hal::contract::SettingValue::Choice("fast".to_owned()),
                }],
            },
        )
        .unwrap();
    let mut rx = manager
        .subscribe(
            &device,
            &SubscriberSpec::new("pipeline", ConsumerClass::Processing, 8),
        )
        .unwrap();
    manager.start_stream(&device).unwrap();
    let mut bytes = Vec::new();
    while let Ok(received) = rx.pop_timeout(Duration::from_secs(2)) {
        assert_eq!(received.lost, 0);
        bytes.extend(bytes_of(&received.item));
    }
    manager.shutdown(Duration::from_secs(10));
    bytes
}
