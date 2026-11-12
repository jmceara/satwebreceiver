// SPDX-License-Identifier: GPL-3.0-or-later

//! The processing metrics of the reception path (task 066) reflect induced loss, overload and a
//! recording, with the simulated driver. The source lives in the binary crate; its module is
//! compiled into this test. No hardware.

#![allow(clippy::unwrap_used, clippy::panic)]

#[path = "../src/reception_metrics.rs"]
mod reception_metrics;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use swr_core::{EventBus, SampleFormat, ThreadManager};
use swr_device::{
    ConnectionSettings, ConsumerClass, DeviceId, DeviceManager, DiscoverySettings, DriverSource,
    SubscriberSpec,
};
use swr_dsp::recording::{RecordingInfo, RecordingLimits};
use swr_monitor::Provenance;
use swr_sdr_hal::contract::{AgcSetting, DeviceSettings, GainMode, Hertz, SamplesPerSecond};
use swr_sdr_hal::simulated::{self, Pacing, Profile, SimulatedUnit};

use reception_metrics::{
    BUFFER_MEMORY, BUFFER_OVERRUNS, POOL_PERCENT, RECORDING_LATENCY, ReceptionSource, SAMPLE_LOSS,
    SAMPLE_RATE, STREAMING,
};
use swr_device::ConnectionManager;
use swr_dsp::recording::Recordings;
use swr_monitor::{MeasurementSource, Reading, Value};

fn value(readings: &[Reading], name: &str) -> Option<f64> {
    readings
        .iter()
        .find(|r| r.name == name)
        .and_then(|r| r.value.as_ref())
        .and_then(Value::as_f64)
}

#[test]
fn the_metrics_reflect_induced_loss_overload_and_recording() {
    let installed = simulated::install(SimulatedUnit {
        pacing: Pacing::RealTime,
        ..SimulatedUnit::new("metrics", Profile::Minimal)
    })
    .unwrap_or_else(|| unreachable!());
    let id = DeviceId::parse("simulated:sn:SIM-metrics").unwrap_or_else(|| unreachable!());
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
    let dir = std::env::temp_dir().join(format!("swr-metrics-{}", std::process::id()));
    let source_connections = connections.clone();
    let recordings = Recordings::new(
        dir.clone(),
        RecordingLimits::default(),
        Arc::new(move |device: &str| {
            let id = DeviceId::parse(device).unwrap_or_else(|| unreachable!());
            let rx = source_connections
                .subscribe(
                    &id,
                    &SubscriberSpec::new("recorder", ConsumerClass::Recording, 64),
                )
                .map_err(|e| Box::new(swr_core::Error::from(e)))?;
            Ok((rx, RecordingInfo::default()))
        }),
        Arc::new(|_: &Path| None),
        ThreadManager::new(),
        "test".to_owned(),
    );
    let mut source = ReceptionSource::new(connections.clone(), recordings.clone());
    assert_eq!(source.specs().len(), 9);
    let idle = source.sample().unwrap_or_default();
    assert_eq!(value(&idle, STREAMING), Some(0.0));
    assert_eq!(value(&idle, SAMPLE_RATE), Some(0.0));

    connections.connect(&id).unwrap_or_else(|_| unreachable!());
    connections
        .configure(
            &id,
            &DeviceSettings {
                frequency: Hertz(100_000_000),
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
    // A stalled pipeline (overrun), a recording (latency), an injected driver loss.
    let _stalled = connections
        .subscribe(
            &id,
            &SubscriberSpec::new("pipeline", ConsumerClass::Processing, 1),
        )
        .unwrap_or_else(|_| unreachable!());
    connections
        .start_stream(&id)
        .unwrap_or_else(|_| unreachable!());
    let recording = recordings
        .start(id.as_str(), None)
        .unwrap_or_else(|_| unreachable!());
    installed.faults().lose_samples(4_000);
    let deadline = Instant::now() + Duration::from_secs(300);
    let readings = loop {
        std::thread::sleep(Duration::from_millis(200));
        let readings = source.sample().unwrap_or_default();
        let ready = value(&readings, SAMPLE_RATE).is_some_and(|r| r > 0.0)
            && value(&readings, SAMPLE_LOSS).is_some_and(|l| l >= 4_000.0)
            && value(&readings, BUFFER_OVERRUNS).is_some_and(|o| o > 0.0)
            && value(&readings, RECORDING_LATENCY).is_some();
        if ready {
            break readings;
        }
        assert!(Instant::now() < deadline, "{readings:?}");
    };
    assert_eq!(value(&readings, STREAMING), Some(1.0));
    assert!(value(&readings, BUFFER_MEMORY).is_some_and(|m| m > 0.0));
    assert!(value(&readings, POOL_PERCENT).is_some());
    let rate = value(&readings, SAMPLE_RATE).unwrap_or(0.0);
    assert!(rate > 100_000.0 && rate < 400_000.0, "{rate}");
    let latency = readings.iter().find(|r| r.name == RECORDING_LATENCY);
    assert_eq!(latency.map(|r| r.provenance), Some(Provenance::Calculated));
    recordings
        .stop(&recording.id)
        .unwrap_or_else(|_| unreachable!());
    connections.shutdown(Duration::from_secs(10));
    simulated::uninstall(installed.descriptor());
    let _ = std::fs::remove_dir_all(dir);
}
