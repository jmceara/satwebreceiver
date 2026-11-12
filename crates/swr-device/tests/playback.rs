// SPDX-License-Identifier: GPL-3.0-or-later

//! IQ file playback through the device manager and the acquisition stage
//! (docs/modules/swr-device.md#acquisition, task 065): played as fast as possible, the file waits
//! for a slow consumer instead of losing blocks, replays deterministically, and its end stops the
//! stream with an event while the device stays connected. No hardware.

#![allow(clippy::unwrap_used, clippy::panic, clippy::cast_possible_truncation)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use swr_core::{EventBus, IqBlock, SampleFormat};
use swr_device::{
    AcquisitionSettings, AcquisitionState, ConnectionEvent, ConnectionManager, ConnectionSettings,
    ConsumerClass, DeviceId, DeviceManager, DiscoverySettings, DriverSource, Lifecycle,
    SubscriberSpec,
};
use swr_sdr_hal::contract::{
    AgcSetting, DeviceSetting, DeviceSettings, GainMode, Hertz, SamplesPerSecond, SettingValue,
};
use swr_sdr_hal::file::{self, FileSources, PACING_KEY, RawFile};

const SAMPLES: u32 = 300_000;
/// A guard against a hang, not an expectation: a loaded machine may be slow.
const WAIT: Duration = Duration::from_secs(60);

fn raw_file() -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("playback");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut data = Vec::with_capacity(SAMPLES as usize * 4);
    for n in 0..SAMPLES {
        let v = (n % 30_000) as i16;
        data.extend_from_slice(&v.to_le_bytes());
        data.extend_from_slice(&(-v).to_le_bytes());
    }
    std::fs::write(dir.join("pb.cs16"), &data).unwrap();
    file::configure(FileSources {
        directories: vec![dir.clone()],
        raw: vec![RawFile {
            name: "pb".to_owned(),
            path: dir.join("pb.cs16"),
            format: SampleFormat::Cs16,
            sample_rate: 1_000_000,
            frequency_hz: 1_694_100_000,
        }],
        metadata: None,
    });
    dir
}

fn play(manager: &ConnectionManager, id: &DeviceId, slow: bool) -> Vec<u8> {
    let mut rx = manager
        .subscribe(
            id,
            &SubscriberSpec::new("pipeline", ConsumerClass::Processing, 4),
        )
        .unwrap();
    manager.start_stream(id).unwrap();
    let mut bytes = Vec::new();
    let deadline = Instant::now() + WAIT;
    while bytes.len() < SAMPLES as usize * 4 {
        assert!(Instant::now() < deadline, "only {} bytes", bytes.len());
        let Ok(received) = rx.pop_timeout(Duration::from_millis(200)) else {
            continue;
        };
        assert_eq!(received.lost, 0, "a consumer of a file never loses a block");
        let IqBlock::Cs16(block) = &received.item else {
            panic!("cs16")
        };
        for s in block.read().samples() {
            bytes.extend_from_slice(&s.i.to_le_bytes());
            bytes.extend_from_slice(&s.q.to_le_bytes());
        }
        if slow {
            std::thread::sleep(Duration::from_micros(300));
        }
    }
    bytes
}

#[test]
fn a_file_played_fast_waits_for_its_consumer_replays_identically_and_ends_cleanly() {
    let dir = raw_file();
    let devices = DeviceManager::new(
        DriverSource::registry(),
        DiscoverySettings::default(),
        EventBus::new(),
    );
    devices.scan_now();
    let id = DeviceId::parse("file:sn:pb").unwrap();
    assert!(devices.list().device(&id).is_some(), "the file is listed");
    // Small blocks and pool: the file must wait for the consumer many times.
    let manager = ConnectionManager::new(
        devices,
        ConnectionSettings {
            acquisition: AcquisitionSettings {
                block_samples: 4096,
                pool_blocks: 8,
                ..AcquisitionSettings::default()
            },
            ..ConnectionSettings::default()
        },
        None,
    );
    let events = manager.events().subscribe(64);
    manager.connect(&id).unwrap();
    manager
        .configure(
            &id,
            &DeviceSettings {
                frequency: Hertz(1_694_100_000),
                sample_rate: SamplesPerSecond(1_000_000),
                bandwidth: None,
                gain: GainMode::Stages(Vec::new()),
                agc: AgcSetting::Off,
                bias_tee: false,
                format: SampleFormat::Cs16,
                device_settings: vec![DeviceSetting {
                    key: PACING_KEY.to_owned(),
                    value: SettingValue::Choice("fast".to_owned()),
                }],
            },
        )
        .unwrap();

    let first = play(&manager, &id, true);
    assert_eq!(first, std::fs::read(dir.join("pb.cs16")).unwrap());
    let status = manager.acquisition(&id).unwrap();
    assert_eq!(status.stream.total_lost(), 0, "{:?}", status.stream);
    assert_eq!(status.stream.exhausted_blocks, 0);

    // The end of the file stops the stream; the device stays connected.
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(delivery) = events.try_recv()
            && matches!(delivery.event, ConnectionEvent::StreamEnded { .. })
        {
            break;
        }
        assert!(Instant::now() < deadline, "no end-of-stream event");
        std::thread::sleep(Duration::from_millis(5));
    }
    let deadline = Instant::now() + WAIT;
    while manager.state(&id).unwrap().lifecycle != Lifecycle::Connected {
        assert!(Instant::now() < deadline, "{:?}", manager.state(&id));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        manager.acquisition(&id).unwrap().state,
        AcquisitionState::Idle
    );

    // Played again, the same bytes: playback is deterministic.
    let second = play(&manager, &id, false);
    assert_eq!(second, first);
    manager.shutdown(Duration::from_secs(10));
}
