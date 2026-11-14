// SPDX-License-Identifier: GPL-3.0-or-later

//! The capability cache and the probe of the device manager (task 204): the capabilities of a
//! device that is not open are read by opening it briefly, never applying what is stored for it,
//! and never touching a device that is owned. Simulated driver; no hardware.

// Test helpers may unwrap and panic.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use swr_core::EventBus;
use swr_device::{
    ConnectionError, ConnectionManager, ConnectionSettings, DeviceId, DeviceManager, DeviceStore,
    DiscoverySettings, DriverSource, ManualClock, ReconnectPolicy, StoredDevice,
};
use swr_sdr_hal::contract::{
    AgcSetting, Decibels, DeviceSettings, GainLevel, GainMode, Hertz, SamplesPerSecond, StageGain,
};
use swr_sdr_hal::simulated::{self, InstalledUnit, Pacing, Profile, SimulatedUnit};

/// A store that holds a Bias-T choice and settings for every device and records every write.
#[derive(Debug, Default)]
struct RecordingStore {
    writes: Mutex<u32>,
}

impl DeviceStore for RecordingStore {
    fn device(&self, _: &DeviceId) -> Option<StoredDevice> {
        Some(StoredDevice {
            connect_at_startup: false,
            reconnect: ReconnectPolicy::default(),
            settings: Some(DeviceSettings {
                frequency: Hertz(137_100_000),
                sample_rate: SamplesPerSecond(250_000),
                bandwidth: None,
                gain: GainMode::Stages(vec![StageGain {
                    stage: "tuner".to_owned(),
                    level: GainLevel::Decibels(Decibels(20.0)),
                }]),
                agc: AgcSetting::Off,
                bias_tee: false,
                format: swr_core::SampleFormat::Cu8,
                device_settings: Vec::new(),
            }),
            bias_tee: true,
        })
    }

    fn startup_devices(&self) -> Vec<DeviceId> {
        Vec::new()
    }

    fn save_settings(&self, _: &DeviceId, _: &DeviceSettings) {
        *self.writes.lock().unwrap() += 1;
    }

    fn save_bias_tee(&self, _: &DeviceId, _: bool) {
        *self.writes.lock().unwrap() += 1;
    }
}

fn unit(name: &str, profile: Profile) -> (InstalledUnit, DeviceId) {
    let installed = simulated::install(SimulatedUnit {
        pacing: Pacing::RealTime,
        ..SimulatedUnit::new(name, profile)
    })
    .unwrap();
    let id = DeviceId::parse(&format!("simulated:sn:SIM-{name}")).unwrap();
    (installed, id)
}

fn manager(max_connected: usize, store: Option<Arc<dyn DeviceStore>>) -> ConnectionManager {
    let devices = DeviceManager::new(
        DriverSource::registry(),
        DiscoverySettings {
            simulated_devices_enabled: true,
            ..DiscoverySettings::default()
        },
        EventBus::new(),
    );
    let manager = ConnectionManager::with_clock(
        devices.clone(),
        ConnectionSettings {
            max_connected,
            command_timeout: Duration::from_secs(5),
            open_timeout: Duration::from_secs(5),
            ..ConnectionSettings::default()
        },
        store,
        Arc::new(ManualClock::new()),
    );
    devices.scan_now();
    manager
}

#[test]
fn nothing_is_cached_before_a_device_is_read() {
    let (_unit, id) = unit("probe-none", Profile::Full);
    let manager = manager(1, None);
    assert!(manager.cached_capabilities(&id).is_none());
}

#[test]
fn a_probe_reads_the_capabilities_of_each_profile_and_releases_the_device() {
    let (_full, full_id) = unit("probe-full", Profile::Full);
    let (_minimal, minimal_id) = unit("probe-minimal", Profile::Minimal);
    let manager = manager(1, None);

    let full = manager.probe_capabilities(&full_id).unwrap();
    assert!(full.capabilities.has_bias_tee());
    assert!(
        manager.connected().is_empty(),
        "the probe releases the device"
    );
    let minimal = manager.probe_capabilities(&minimal_id).unwrap();
    assert!(!minimal.capabilities.has_bias_tee());
    assert_ne!(full.capabilities, minimal.capabilities);

    // What the probe read is what a connection reads, and it stays after the release.
    manager.connect(&full_id).unwrap();
    assert_eq!(
        manager.capabilities(&full_id).unwrap(),
        *full.capabilities,
        "a probe reports the capabilities of the unit, not another set"
    );
    manager.disconnect(&full_id).unwrap();
    assert_eq!(
        manager.cached_capabilities(&full_id).unwrap().capabilities,
        full.capabilities
    );
}

#[test]
fn a_probe_never_touches_a_device_that_is_owned() {
    let (_unit, id) = unit("probe-owned", Profile::Full);
    let manager = manager(1, None);
    manager.connect(&id).unwrap();
    assert!(matches!(
        manager.probe_capabilities(&id),
        Err(ConnectionError::AlreadyConnected)
    ));
    assert_eq!(manager.connected(), vec![id.clone()], "still owned");
    // An owned device has its capabilities in the cache from the connection.
    assert!(manager.cached_capabilities(&id).is_some());
    manager.disconnect(&id).unwrap();
}

#[test]
fn a_probe_waits_for_a_free_place_like_a_connection() {
    let (_first, first) = unit("probe-limit-a", Profile::Full);
    let (_second, second) = unit("probe-limit-b", Profile::Full);
    let manager = manager(1, None);
    manager.connect(&first).unwrap();
    assert!(matches!(
        manager.probe_capabilities(&second),
        Err(ConnectionError::LimitReached { limit: 1 })
    ));
    assert!(manager.cached_capabilities(&second).is_none());
    manager.disconnect(&first).unwrap();
    assert!(manager.probe_capabilities(&second).is_ok());
}

#[test]
fn a_probe_applies_and_stores_nothing_and_never_powers_the_bias_t() {
    let (installed, id) = unit("probe-bias", Profile::Full);
    let store = Arc::new(RecordingStore::default());
    let manager = manager(1, Some(store.clone()));
    // The store holds Bias-T on: a connection would switch it on, a probe must not.
    manager.probe_capabilities(&id).unwrap();
    assert!(!installed.faults().bias_tee_output());
    assert_eq!(*store.writes.lock().unwrap(), 0, "a probe writes nothing");
}

#[test]
fn a_device_that_is_not_listed_cannot_be_probed() {
    let manager = manager(1, None);
    let missing = DeviceId::parse("simulated:sn:SIM-probe-missing").unwrap();
    assert!(matches!(
        manager.probe_capabilities(&missing),
        Err(ConnectionError::NotListed)
    ));
}
