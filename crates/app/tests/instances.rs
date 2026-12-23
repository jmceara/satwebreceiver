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

#[allow(dead_code)]
#[path = "../src/instances.rs"]
mod instances;
#[allow(dead_code)]
#[path = "../src/meteor_lrpt.rs"]
mod meteor_lrpt;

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
    DeviceStore, DiscoverySettings, DriverSource, ReconnectPolicy, StoredDevice, SubscriberSpec,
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
        pass_gate: None,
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
    let mut service = instances::AutostartService::new(manager.clone(), &configuration);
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

/// Saves `change` applied to the current `pipelines.instances` through the configuration manager,
/// as the Configuration page does.
fn save(
    configuration: &ConfigManager,
    change: impl FnOnce(&mut BTreeMap<String, PipelineInstance>),
) {
    let snapshot = configuration.snapshot();
    let mut document = snapshot.settings().clone();
    change(&mut document.pipelines.instances);
    configuration
        .apply(snapshot.revision(), document)
        .unwrap_or_else(|e| panic!("{e:?}"));
}

fn wait(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !condition() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn passband_of(manager: &swr_pipeline::InstanceManager, name: &str) -> swr_plugin::ParameterValue {
    let view = manager.view(name).unwrap();
    let filter = view.stages.iter().find(|s| s.id == "filter").unwrap();
    filter
        .parameters
        .iter()
        .find(|p| p.descriptor.key == "passband_hz")
        .unwrap()
        .value
        .clone()
}

/// Task 232 (ADR-023): a reception saved in the configuration is registered without a restart and
/// can be started; a save never interrupts a running reception, which is marked "restart needed"
/// and takes the saved definition when it restarts; a reception saved with `autostart` starts on
/// its own, here against the simulated driver.
#[test]
fn a_saved_instance_is_applied_without_a_restart_and_a_running_one_is_never_interrupted() {
    use swr_sdr_hal::simulated::{self, Pacing, Profile, SimulatedUnit};

    let installed = simulated::install(SimulatedUnit {
        pacing: Pacing::RealTime,
        ..SimulatedUnit::new("app-instances-saved", Profile::Minimal)
    })
    .unwrap();
    let sim = "simulated:sn:SIM-app-instances-saved";
    let id = DeviceId::parse(sim).unwrap();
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
                sample_rate: SamplesPerSecond(u64::from(RATE)),
                bandwidth: None,
                gain: GainMode::Stages(Vec::new()),
                agc: AgcSetting::Off,
                bias_tee: false,
                format: SampleFormat::Cu8,
                device_settings: Vec::new(),
            },
        )
        .unwrap();

    // No instance at startup.
    let configuration = Arc::new(ConfigManager::with_validator(
        Settings::default(),
        EventBus::new(),
        Validator::default(),
    ));
    let mut builder = RegistryBuilder::new(
        Box::new(|d| validate(d).map(|_| ()).map_err(|_| "invalid".to_owned())),
        PlatformTarget::current(),
    );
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
        instances::Reception {
            stages: swr_pipeline::StageRegistry::with_catalog(),
            sinks: None,
            prepare: None,
        },
    );
    assert_eq!(manager.names(), Vec::<String>::new());
    let shutdown = ShutdownSignal::new();
    let removed: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
    let removed_sink = Arc::clone(&removed);
    let mut service = instances::AutostartService::new(manager.clone(), &configuration)
        .with_removed_hook(Arc::new(move |name: &str| {
            removed_sink.lock().unwrap().push(name.to_owned());
        }));
    service.start(shutdown.clone()).unwrap();

    // A reception saved without autostart is listed, idle, and starts on request.
    save(&configuration, |instances| {
        instances.insert("manual".to_owned(), instance("headless", sim, false));
    });
    wait("the saved instance is registered", || {
        manager.names() == ["manual"]
    });
    let view = manager.view("manual").unwrap();
    assert_eq!(view.state.kind(), StateKind::Available);
    assert!(!view.restart_needed);
    assert!(
        registry.controller(sim).is_none(),
        "nothing starts by itself"
    );
    manager.start("manual").unwrap();
    let controller = registry.controller(sim).unwrap();
    wait("the reception receives blocks", || {
        controller.status().source.is_some_and(|s| s.delivered > 0)
    });

    // Saved again with another value while it runs: it keeps running, marked.
    save(&configuration, |instances| {
        let manual = instances.get_mut("manual").unwrap();
        manual.parameters.get_mut("filter").unwrap().insert(
            "passband_hz".to_owned(),
            PipelineParameter::Float(Real(40_000.0)),
        );
    });
    wait("the running instance is marked", || {
        manager.view("manual").unwrap().restart_needed
    });
    let before = controller.status().source.map_or(0, |s| s.delivered);
    wait("the reception keeps receiving", || {
        controller
            .status()
            .source
            .is_some_and(|s| s.delivered > before)
    });
    assert!(
        controller.status().running,
        "a save never stops a reception"
    );
    assert_eq!(
        passband_of(&manager, "manual"),
        swr_plugin::ParameterValue::Float(50_000.0)
    );
    // The restart from the Pipeline Manager takes the saved definition.
    manager.restart("manual").unwrap();
    let view = manager.view("manual").unwrap();
    assert!(!view.restart_needed);
    assert_eq!(
        passband_of(&manager, "manual"),
        swr_plugin::ParameterValue::Float(40_000.0)
    );
    manager.stop("manual").unwrap();

    // Removed while stopped and replaced by a reception with autostart: it starts on its own.
    save(&configuration, |instances| {
        instances.remove("manual");
        instances.insert("auto".to_owned(), instance("headless", sim, true));
    });
    wait("the saved list is applied", || manager.names() == ["auto"]);
    // The instance the configuration no longer has is reported to the hook (task 342).
    wait("the removal is reported", || {
        *removed.lock().unwrap() == ["manual"]
    });
    wait("the autostart instance runs", || {
        registry
            .controller(sim)
            .is_some_and(|c| c.status().source.is_some_and(|s| s.delivered > 0))
    });
    let view = manager.view("auto").unwrap();
    assert!(view.last_error.is_none());
    assert!(
        matches!(
            view.state.kind(),
            StateKind::Initializing | StateKind::Running | StateKind::Warning
        ),
        "{:?}",
        view.state
    );

    shutdown.trigger();
    service.stop();
    let _ = registry.shutdown_all(Duration::from_secs(10));
    connections.shutdown(Duration::from_secs(10));
    simulated::uninstall(installed.descriptor());
}

/// A store that holds the settings of one device, as the `sdr.devices` entry the interface saves.
#[derive(Debug)]
struct OneDevice {
    id: DeviceId,
    settings: DeviceSettings,
}

impl DeviceStore for OneDevice {
    fn device(&self, id: &DeviceId) -> Option<StoredDevice> {
        (*id == self.id).then(|| StoredDevice {
            connect_at_startup: false,
            reconnect: ReconnectPolicy::default(),
            settings: Some(self.settings.clone()),
            bias_tee: false,
        })
    }
    fn startup_devices(&self) -> Vec<DeviceId> {
        Vec::new()
    }
    fn save_settings(&self, _id: &DeviceId, _settings: &DeviceSettings) {}
    fn save_bias_tee(&self, _id: &DeviceId, _enabled: bool) {}
}

/// Task 234 (ADR-023): a receiver that is detected, configured and not connected is connected by
/// the station when a reception saved with `autostart` needs it, with the stored settings, so the
/// simple setup works without a restart; the Bias-T stays off.
#[test]
fn a_saved_reception_connects_its_detected_receiver_without_a_restart() {
    use swr_sdr_hal::simulated::{self, Pacing, Profile, SimulatedUnit};

    let installed = simulated::install(SimulatedUnit {
        pacing: Pacing::RealTime,
        ..SimulatedUnit::new("app-instances-connect", Profile::Minimal)
    })
    .unwrap();
    let sim = "simulated:sn:SIM-app-instances-connect";
    let id = DeviceId::parse(sim).unwrap();
    let devices = DeviceManager::new(
        DriverSource::registry(),
        DiscoverySettings {
            simulated_devices_enabled: true,
            ..DiscoverySettings::default()
        },
        EventBus::new(),
    );
    devices.scan_now();
    let store = OneDevice {
        id: id.clone(),
        settings: DeviceSettings {
            frequency: Hertz(1_694_100_000),
            sample_rate: SamplesPerSecond(u64::from(RATE)),
            bandwidth: None,
            gain: GainMode::Stages(Vec::new()),
            agc: AgcSetting::Off,
            bias_tee: false,
            format: SampleFormat::Cu8,
            device_settings: Vec::new(),
        },
    };
    let connections = ConnectionManager::new(
        devices,
        ConnectionSettings::default(),
        Some(Arc::new(store)),
    );
    // Listed, never connected: the state before the operator saves anything.
    assert_eq!(connections.connected(), Vec::<DeviceId>::new());

    let configuration = Arc::new(ConfigManager::with_validator(
        Settings::default(),
        EventBus::new(),
        Validator::default(),
    ));
    let mut builder = RegistryBuilder::new(
        Box::new(|d| validate(d).map(|_| ()).map_err(|_| "invalid".to_owned())),
        PlatformTarget::current(),
    );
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
        instances::Reception {
            stages: swr_pipeline::StageRegistry::with_catalog(),
            sinks: None,
            prepare: None,
        },
    );
    let shutdown = ShutdownSignal::new();
    let mut service = instances::AutostartService::new(manager.clone(), &configuration);
    service.start(shutdown.clone()).unwrap();

    save(&configuration, |instances| {
        instances.insert("simple".to_owned(), instance("headless", sim, true));
    });
    wait("the receiver is connected and the reception runs", || {
        registry
            .controller(sim)
            .is_some_and(|c| c.status().source.is_some_and(|s| s.delivered > 0))
    });
    assert_eq!(connections.connected(), std::slice::from_ref(&id));
    let status = connections.status(&id).unwrap();
    assert!(
        status.settings.is_some_and(|s| !s.bias_tee),
        "the Bias-T is never switched on by the station"
    );
    assert!(manager.view("simple").unwrap().last_error.is_none());

    shutdown.trigger();
    service.stop();
    let _ = registry.shutdown_all(Duration::from_secs(10));
    connections.shutdown(Duration::from_secs(10));
    simulated::uninstall(installed.descriptor());
}
