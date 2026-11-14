// SPDX-License-Identifier: GPL-3.0-or-later

//! Headless operation (task 074, docs/operations/configuration.md#pipeline-instances): with only
//! the configuration, an instance marked `autostart` is built from its plugin's definition and
//! started when its source is connected, here a recorded IQ file played by the file source, and
//! every block is processed. An instance that cannot start is logged and left in `Error` while
//! the others run. A test plugin; no hardware.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::cast_possible_truncation
)]

#[path = "../src/instances.rs"]
mod instances;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use swr_config::{
    ConfigManager, PipelineInstance, PipelineParameter, PipelineSource, Real, Settings, Validator,
};
use swr_core::SampleFormat;
use swr_core::{
    EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo, ProfileOverrides, Service,
    ShutdownSignal, ThreadManager,
};
use swr_device::{
    ConnectionError, ConnectionManager, ConnectionSettings, ConsumerClass, DeviceId, DeviceManager,
    DiscoverySettings, DriverSource, SubscriberSpec,
};
use swr_pipeline::{Pipelines, StateKind, validate};
use swr_plugin::testing::TestPlugin;
use swr_plugin::{
    CONTRACT_VERSION, CapacityClass, DataKind, Endpoint, LinkCapacity, LinkDescriptor, NoActivity,
    PipelineDescriptor, PlatformTarget, PortDescriptor, RegistryBuilder, StageDescriptor, Version,
};
use swr_sdr_hal::contract::{AgcSetting, DeviceSettings, GainMode, Hertz, SamplesPerSecond};

const RATE: u32 = 250_000;
const BLOCK: usize = 65_536;
const BLOCKS: u64 = 8;
const PATIENCE: Duration = Duration::from_secs(300);
const FILE: &str = "file:sn:headless-input";

fn recording(id: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("app-instances");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let samples = BLOCK * BLOCKS as usize;
    let data: Vec<u8> = (0..samples * 2).map(|n| (n * 31 % 251) as u8).collect();
    std::fs::write(dir.join(format!("{id}.sigmf-data")), data).unwrap();
    let meta = format!(
        r#"{{"global":{{"core:datatype":"cu8","core:sample_rate":{RATE}.0,"core:version":"1.0.0"}},"captures":[{{"core:sample_start":0,"core:frequency":1694100000.0}}],"annotations":[]}}"#
    );
    std::fs::write(dir.join(format!("{id}.sigmf-meta")), meta).unwrap();
    dir
}

/// The binding of the composition root (`crates/app/src/pipelines.rs`).
fn pipelines(connections: &ConnectionManager, threads: ThreadManager) -> Pipelines {
    let source = connections.clone();
    Pipelines::new(
        threads,
        Arc::new(move |device: &str| {
            let source = source.clone();
            let device = device.to_owned();
            Box::new(move || {
                let id = DeviceId::parse(&device).unwrap();
                let receiver = source
                    .subscribe(
                        &id,
                        &SubscriberSpec::new("pipeline", ConsumerClass::Processing, 8),
                    )
                    .map_err(|e| Box::new(swr_core::Error::from(e)))?;
                match source.start_stream(&id) {
                    Ok(()) | Err(ConnectionError::StreamBusy) => {}
                    Err(e) => return Err(Box::new(swr_core::Error::from(e))),
                }
                Ok(receiver)
            })
        }),
    )
}

/// The catalog chain a plugin declares: convert, DC block, shift, low-pass (no product sink).
fn definition() -> PipelineDescriptor {
    let stage = |id: &str, kind: &str, input, last: bool| StageDescriptor {
        id: id.to_owned(),
        kind: kind.to_owned(),
        inputs: vec![PortDescriptor::new("in", input)],
        outputs: if last {
            Vec::new()
        } else {
            vec![PortDescriptor::new("out", DataKind::Complex)]
        },
    };
    let link = |from: Endpoint, to: &str| {
        LinkDescriptor::new(
            from,
            Endpoint::stage(to, "in"),
            LinkCapacity::Class(CapacityClass::Decode),
        )
    };
    PipelineDescriptor {
        id: "headless-chain".to_owned(),
        name: "Headless chain".to_owned(),
        version: Version::new(1, 0, 0),
        contract_version: CONTRACT_VERSION,
        stages: vec![
            stage("convert", "engine.convert", DataKind::Iq, false),
            stage("dc", "engine.dc_block", DataKind::Complex, false),
            stage("shift", "engine.frequency_shift", DataKind::Complex, false),
            stage("filter", "engine.lowpass", DataKind::Complex, true),
        ],
        links: vec![
            LinkDescriptor::new(
                Endpoint::Source,
                Endpoint::stage("convert", "in"),
                LinkCapacity::Class(CapacityClass::Processing),
            ),
            link(Endpoint::stage("convert", "out"), "dc"),
            link(Endpoint::stage("dc", "out"), "shift"),
            link(Endpoint::stage("shift", "out"), "filter"),
        ],
    }
}

fn instance(plugin: &str, source: &str, autostart: bool) -> PipelineInstance {
    PipelineInstance {
        plugin: plugin.to_owned(),
        pipeline: "headless-chain".to_owned(),
        source: PipelineSource::Device(source.to_owned()),
        satellite: None,
        parameters: BTreeMap::from([(
            "filter".to_owned(),
            BTreeMap::from([
                // Written as a whole number: the descriptor's kind decides.
                (
                    "passband_hz".to_owned(),
                    PipelineParameter::Float(Real(50_000.0)),
                ),
                (
                    "transition_hz".to_owned(),
                    PipelineParameter::Float(Real(20_000.0)),
                ),
            ]),
        )]),
        autostart,
    }
}

#[test]
fn an_autostart_instance_runs_from_the_configuration_and_a_failing_one_leaves_the_others_running() {
    let dir = recording("headless-input");
    swr_sdr_hal::file::configure(swr_sdr_hal::file::FileSources {
        directories: vec![dir],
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
    let id = DeviceId::parse(FILE).unwrap();
    let connections = ConnectionManager::new(devices, ConnectionSettings::default(), None);
    connections.connect(&id).unwrap();
    connections
        .configure(
            &id,
            &DeviceSettings {
                frequency: Hertz(1_694_100_000),
                sample_rate: SamplesPerSecond(u64::from(RATE)),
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

    // The configuration: one good instance, one naming a plugin that is not registered.
    let mut settings = Settings::default();
    settings
        .pipelines
        .instances
        .insert("headless".to_owned(), instance("headless", FILE, true));
    settings
        .pipelines
        .instances
        .insert("absent-plugin".to_owned(), instance("absent", FILE, true));
    let configuration = Arc::new(ConfigManager::with_validator(
        settings,
        EventBus::new(),
        Validator::default(),
    ));

    let mut builder = RegistryBuilder::new(
        Box::new(|d| validate(d).map(|_| ()).map_err(|_| "invalid".to_owned())),
        PlatformTarget::current(),
    );
    // The test plugin needs 2 MS/s by default; this recording is played at 250 kS/s.
    let plugin = TestPlugin::new("headless").with(|m| {
        m.available_pipelines = Some(vec![definition()]);
        if let Some(hardware) = &mut m.hardware_requirements {
            hardware.min_sample_rate = f64::from(RATE);
            hardware.min_bandwidth_hz = f64::from(RATE) / 2.0;
        }
    });
    builder
        .register(&plugin)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let plugins = Arc::new(builder.build(Arc::new(NoActivity)));

    let platform = Platform::from_description(
        PlatformDescription::from_identification(PlatformInfo::detect(), OsFamily::Linux),
        &ProfileOverrides::new(),
    );
    let threads = ThreadManager::new();
    let registry = pipelines(&connections, threads.clone());
    let manager = instances::manager(
        plugins,
        platform.profile(),
        registry.clone(),
        &connections,
        &configuration,
        // Only the engine catalog: no plugin stage, no product sink, no preparation.
        instances::Reception {
            stages: swr_pipeline::StageRegistry::with_catalog(),
            sinks: None,
            prepare: None,
        },
    );
    // Before any start: the good instance is available, the other is in error with its reason.
    assert_eq!(
        manager.view("headless").unwrap().state.kind(),
        StateKind::Available
    );
    let broken = manager.view("absent-plugin").unwrap();
    assert_eq!(broken.state.kind(), StateKind::Error);
    assert_eq!(
        broken.last_error.as_ref().unwrap().code,
        "pipeline.instance_invalid"
    );

    // The service starts both; the failure does not stop the other or the service.
    let shutdown = ShutdownSignal::new();
    let mut service = instances::AutostartService::new(manager.clone());
    service.start(shutdown.clone()).unwrap();
    let deadline = Instant::now() + PATIENCE;
    let controller = loop {
        if let Some(controller) = registry.controller(FILE) {
            break controller;
        }
        assert!(Instant::now() < deadline, "the instance never started");
        std::thread::sleep(Duration::from_millis(10));
    };
    // Every block of the file reaches the pipeline built from the plugin's definition.
    loop {
        let taken = controller.status().source.map_or(0, |s| s.delivered);
        if taken == BLOCKS {
            break;
        }
        assert!(taken <= BLOCKS, "{taken}");
        assert!(Instant::now() < deadline, "only {taken} blocks taken");
        std::thread::sleep(Duration::from_millis(10));
    }
    let view = manager.view("headless").unwrap();
    assert!(view.last_error.is_none());
    assert!(
        !matches!(view.state.kind(), StateKind::Error | StateKind::Available),
        "{:?}",
        view.state
    );
    assert_eq!(view.stages.len(), 4);
    assert!(view.stages.iter().all(|s| s.version.is_some()));
    // The values of the file reached the stage (a whole number would be coerced to a real).
    let filter = view.stages.iter().find(|s| s.id == "filter").unwrap();
    let passband = filter
        .parameters
        .iter()
        .find(|p| p.descriptor.key == "passband_hz")
        .unwrap();
    assert_eq!(passband.value, swr_plugin::ParameterValue::Float(50_000.0));
    let broken = manager.view("absent-plugin").unwrap();
    assert_eq!(broken.state.kind(), StateKind::Error);

    // The operator's stop frees the source; a parameter change is stored in the configuration.
    manager.stop("headless").unwrap();
    assert_eq!(
        manager.view("headless").unwrap().state.kind(),
        StateKind::Stopped
    );
    manager
        .set_parameters(
            "headless",
            &[(
                "filter".to_owned(),
                "passband_hz".to_owned(),
                swr_plugin::ParameterValue::Float(40_000.0),
            )],
        )
        .unwrap();
    let stored = configuration.snapshot();
    assert_eq!(
        stored.settings().pipelines.instances["headless"].parameters["filter"]["passband_hz"],
        PipelineParameter::Float(Real(40_000.0))
    );

    shutdown.trigger();
    service.stop();
    let _ = registry.shutdown_all(Duration::from_secs(10));
    connections.shutdown(Duration::from_secs(10));
}
