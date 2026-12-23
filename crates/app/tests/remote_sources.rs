// SPDX-License-Identifier: GPL-3.0-or-later

//! Several remote sources and pipelines at once (task 284, ADR-034 decision 5): three reception
//! pipelines run together, one on a local receiver (the simulated driver), one on an `rtl_tcp`
//! server and one on a `SpyServer`, each server on its own port of loopback. Each server is
//! switched off and on in turn, then both at once, each time for longer than the maximum
//! back-off: the pipeline of that host waits and resumes by itself, the others never stop and
//! lose nothing. The connection limit counts the three sources; a reconnecting source keeps its
//! slot and a configured source nobody connected takes none. A `SpyServer` controlled by another
//! client runs alongside: its instance starts only while the server is on the satellite's
//! frequency and stops with `pipeline.source_read_only` when the controller retunes, then resumes.
//!
//! No network beyond loopback, no receiver. The tests run pipelines, so they are serialized.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::cast_precision_loss
)]

#[allow(dead_code)]
#[path = "../src/instances.rs"]
mod instances;
#[allow(dead_code)]
#[path = "../src/meteor_lrpt.rs"]
mod meteor_lrpt;
#[allow(dead_code)]
#[path = "../src/tuning.rs"]
mod tuning;

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use swr_config::{
    ConfigManager, PipelineInstance, PipelineParameter, PipelineSource, Real, Settings, Validator,
};
use swr_core::{
    EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo, ProfileOverrides,
    SampleFormat, Service, ShutdownSignal, ThreadManager,
};
use swr_device::{
    AcquisitionSettings, ConnectionError, ConnectionManager, ConnectionSettings, ConsumerClass,
    DeviceId, DeviceManager, DiscoverySettings, DriverSource, ReconnectPolicy, RemoteSource,
    StaticRemoteSources, SubscriberSpec,
};
use swr_pipeline::{InstanceManager, Pipelines, StateKind, validate};
use swr_plugin::testing::TestPlugin;
use swr_plugin::{
    CONTRACT_VERSION, CapacityClass, DataKind, Endpoint, LinkCapacity, LinkDescriptor, NoActivity,
    PipelineDescriptor, PlatformTarget, PortDescriptor, RegistryBuilder, StageDescriptor, Version,
};
use swr_satellite::{Catalog, SatelliteManager};
use swr_sdr_hal::DriverId;
use swr_sdr_hal::contract::{
    AgcSetting, Decibels, DeviceSettings, GainLevel, GainMode, Hertz, SamplesPerSecond, StageGain,
};
use swr_sdr_hal::simulated::{self, InstalledUnit, Pacing, Profile, SimulatedUnit};
use swr_sdr_hal::testing::net_server::{ServerScript, TestServer};
use swr_sdr_hal::testing::spyserver_server::{SpyServerHost, SpyServerScript};

/// A guard against a hang, not an expectation.
const WAIT: Duration = Duration::from_secs(60);
/// How long a host stays off: longer than the maximum back-off of the sources.
const OFF: Duration = Duration::from_secs(3);
/// The longest wait between two reconnection attempts of a source.
const MAX_BACKOFF: Duration = Duration::from_secs(1);
/// The satellite profile of the read-only test and its frequency in the built-in catalog.
const SATELLITE: &str = "goes-18";
const SATELLITE_HZ: u32 = 1_694_100_000;

/// The tests run pipelines: one at a time (docs/development/testing.md).
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---- the servers -----------------------------------------------------------------------------

/// An `rtl_tcp` server with an R820T: 250 kS/s of 8-bit IQ.
fn rtl_tcp_script() -> ServerScript {
    let mut greeting = b"RTL0".to_vec();
    greeting.extend_from_slice(&5_u32.to_be_bytes());
    greeting.extend_from_slice(&29_u32.to_be_bytes());
    ServerScript {
        greeting,
        rate: Some(500_000),
        chunk_bytes: 8192,
        ..ServerScript::default()
    }
}

/// A `SpyServer` host that can be switched off and on again on the same port.
struct Spy {
    host: SpyServerHost,
    address: SocketAddr,
    script: SpyServerScript,
}

impl Spy {
    fn start(script: SpyServerScript) -> Self {
        let host = SpyServerHost::start(script.clone()).unwrap();
        let address = SocketAddr::from(([127, 0, 0, 1], host.port()));
        Self {
            host,
            address,
            script,
        }
    }

    fn stop(&mut self) {
        self.host.stop();
    }

    fn restart(&mut self) {
        self.host = SpyServerHost::start_at(self.address, self.script.clone()).unwrap();
    }
}

fn remote(name: &str, driver: DriverId, port: u16) -> RemoteSource {
    let mut source = RemoteSource::new(name, driver, "127.0.0.1", port);
    source.endpoint.connect_timeout = Duration::from_secs(2);
    source.policy = ReconnectPolicy {
        enabled: true,
        initial_interval: Duration::from_millis(500),
        max_interval: MAX_BACKOFF,
    };
    source
}

// ---- the station -----------------------------------------------------------------------------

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

/// The catalog chain: convert, DC block, shift, low-pass (no product sink).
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
        id: "remote-chain".to_owned(),
        name: "Remote chain".to_owned(),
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

fn instance(source: &DeviceId, satellite: Option<&str>) -> PipelineInstance {
    PipelineInstance {
        plugin: "remote".to_owned(),
        pipeline: "remote-chain".to_owned(),
        source: PipelineSource::Device(source.to_string()),
        satellite: satellite.map(str::to_owned),
        parameters: BTreeMap::from([(
            "filter".to_owned(),
            BTreeMap::from([
                (
                    "passband_hz".to_owned(),
                    PipelineParameter::Float(Real(30_000.0)),
                ),
                (
                    "transition_hz".to_owned(),
                    PipelineParameter::Float(Real(20_000.0)),
                ),
            ]),
        )]),
        autostart: true,
        pass_gate: None,
    }
}

struct Station {
    connections: ConnectionManager,
    pipelines: Pipelines,
    manager: InstanceManager,
    service: instances::AutostartService,
    shutdown: ShutdownSignal,
}

impl Station {
    /// The station with the remote `sources` configured, `max_connected` and the instances.
    fn start(
        sources: Vec<RemoteSource>,
        max_connected: usize,
        connect: &[(&DeviceId, DeviceSettings)],
        instances: &[(&str, PipelineInstance)],
    ) -> Self {
        let platform = Platform::from_description(
            PlatformDescription::from_identification(PlatformInfo::detect(), OsFamily::Linux),
            &ProfileOverrides::new(),
        );
        let devices = DeviceManager::new(
            DriverSource::registry(),
            DiscoverySettings {
                simulated_devices_enabled: true,
                ..DiscoverySettings::default()
            },
            EventBus::new(),
        );
        devices.set_remote_sources(Arc::new(StaticRemoteSources::new(sources)));
        devices.scan_now();
        let connections = ConnectionManager::new(
            devices,
            ConnectionSettings {
                max_connected,
                // The blocks the stages are built for: the block size follows the profile of the
                // machine, as in the application.
                acquisition: AcquisitionSettings::from_profile(platform.profile()),
                ..ConnectionSettings::default()
            },
            None,
        );
        for (id, settings) in connect {
            connections.connect(id).unwrap();
            connections.configure(id, settings).unwrap();
        }
        let mut settings = Settings::default();
        for (name, instance) in instances {
            settings
                .pipelines
                .instances
                .insert((*name).to_owned(), instance.clone());
        }
        let configuration = Arc::new(ConfigManager::with_validator(
            settings,
            EventBus::new(),
            Validator::default(),
        ));
        let mut builder = RegistryBuilder::new(
            Box::new(|d| validate(d).map(|_| ()).map_err(|_| "invalid".to_owned())),
            PlatformTarget::current(),
        );
        let plugin = TestPlugin::new("remote").with(|m| {
            m.available_pipelines = Some(vec![definition()]);
            // The protocol of the satellite's transmission, so that the profile applies.
            m.protocol = Some("goes-hrit".to_owned());
            m.supported_satellites = Some(vec![SATELLITE.to_owned()]);
            if let Some(hardware) = &mut m.hardware_requirements {
                hardware.min_sample_rate = 100_000.0;
                hardware.min_bandwidth_hz = 50_000.0;
            }
        });
        builder
            .register(&plugin)
            .unwrap_or_else(|e| panic!("{e:?}"));
        let plugins = Arc::new(builder.build(Arc::new(NoActivity)));
        let pipelines = pipelines(&connections, ThreadManager::new());
        let manager = instances::manager(
            plugins,
            platform.profile(),
            pipelines.clone(),
            &connections,
            &configuration,
            instances::Reception {
                stages: swr_pipeline::StageRegistry::with_catalog(),
                sinks: None,
                prepare: Some(tuning::source_preparer(
                    connections.clone(),
                    Arc::new(SatelliteManager::new(Catalog::builtin())),
                    Arc::clone(&configuration),
                )),
            },
        );
        let shutdown = ShutdownSignal::new();
        let mut service = instances::AutostartService::new(manager.clone(), &configuration)
            .with_read_only_watch(&connections);
        service.start(shutdown.clone()).unwrap();
        Self {
            connections,
            pipelines,
            manager,
            service,
            shutdown,
        }
    }

    /// Samples the pipeline on `source` has taken; `None` when it does not run.
    fn delivered(&self, source: &DeviceId) -> Option<u64> {
        self.pipelines
            .controller(source.as_str())
            .map(|c| c.status().source.map_or(0, |s| s.delivered))
    }

    /// Waits until the pipeline on `source` has taken more than `after` blocks.
    fn wait_flowing(&self, source: &DeviceId, after: u64) {
        let deadline = Instant::now() + WAIT;
        while self.delivered(source).is_none_or(|d| d <= after) {
            assert!(
                Instant::now() < deadline,
                "the pipeline on {source} does not receive: {:?}",
                self.manager.views()
            );
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// What the pipeline on `source` lost so far: samples the driver lost, stream interruptions
    /// and blocks its subscription missed.
    fn losses(&self, source: &DeviceId) -> (u64, u64, u64) {
        let acquisition = self.connections.acquisition(source).unwrap();
        let missed = acquisition.subscribers.iter().map(|s| s.queue.lost()).sum();
        (
            acquisition.stream.samples_lost,
            acquisition.stream.interruptions,
            missed,
        )
    }

    fn state(&self, name: &str) -> StateKind {
        self.manager.view(name).unwrap().state.kind()
    }

    /// The instance runs with no condition (a pipeline is `Initializing` until its stages report).
    fn healthy(&self, name: &str) -> bool {
        matches!(
            self.state(name),
            StateKind::Initializing | StateKind::Running
        )
    }

    /// Waits until the instance runs with no condition again: the `no input` warning of a source
    /// that was off clears some time after its samples resume, which depends on the machine.
    fn wait_healthy(&self, name: &str) {
        let deadline = Instant::now() + WAIT;
        while !self.healthy(name) {
            assert!(
                Instant::now() < deadline,
                "{name} does not recover: {:?}",
                self.state(name)
            );
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn stop(mut self) {
        self.shutdown.trigger();
        self.service.stop();
        for name in self.manager.names() {
            let _ = self.manager.stop(&name);
        }
        self.connections.shutdown(WAIT);
    }
}

// ---- settings ----------------------------------------------------------------------------------

fn usb_settings() -> DeviceSettings {
    DeviceSettings {
        frequency: Hertz(137_100_000),
        sample_rate: SamplesPerSecond(250_000),
        bandwidth: None,
        gain: GainMode::Stages(vec![StageGain {
            stage: "tuner".to_owned(),
            level: GainLevel::Decibels(Decibels(20.0)),
        }]),
        agc: AgcSetting::Off,
        bias_tee: false,
        format: SampleFormat::Cu8,
        device_settings: Vec::new(),
    }
}

fn rtl_tcp_settings() -> DeviceSettings {
    DeviceSettings {
        frequency: Hertz(137_900_000),
        gain: GainMode::Overall(Decibels(20.7)),
        ..usb_settings()
    }
}

fn spyserver_settings(frequency: u32) -> DeviceSettings {
    DeviceSettings {
        frequency: Hertz(u64::from(frequency)),
        // 2.4 MS/s decimated by 16.
        sample_rate: SamplesPerSecond(150_000),
        gain: GainMode::Stages(vec![StageGain {
            stage: "gain".to_owned(),
            level: GainLevel::Index(10),
        }]),
        format: SampleFormat::Cs16,
        ..usb_settings()
    }
}

fn usb_unit(name: &str) -> InstalledUnit {
    simulated::install(SimulatedUnit {
        pacing: Pacing::RealTime,
        ..SimulatedUnit::new(name, Profile::Minimal)
    })
    .unwrap()
}

// ---- tests -----------------------------------------------------------------------------------

/// The unaffected pipelines run and lose nothing while `outage` switches hosts off and on.
fn unaffected_through(station: &Station, names: &[(&str, &DeviceId)], outage: impl FnOnce()) {
    let before: Vec<_> = names
        .iter()
        .map(|(_, id)| (station.delivered(id).unwrap(), station.losses(id)))
        .collect();
    outage();
    for ((name, id), (delivered, losses)) in names.iter().zip(before) {
        station.wait_flowing(id, delivered);
        assert_eq!(station.losses(id), losses, "{name} lost samples");
        assert!(station.healthy(name), "{name}: {:?}", station.state(name));
    }
}

/// Switches a host off for longer than the maximum back-off, checks that its pipeline waits
/// without an error, then on again, and that the pipeline resumes by itself.
fn off_and_on(station: &Station, affected: &[(&str, &DeviceId)], mut power: impl FnMut(bool)) {
    power(false);
    let left = Instant::now();
    // The source keeps its slot and its pipeline while the host is off.
    let deadline = Instant::now() + WAIT;
    for (name, id) in affected {
        while station
            .connections
            .state(id)
            .is_some_and(|s| s.lifecycle != swr_device::Lifecycle::Reconnecting)
        {
            assert!(
                Instant::now() < deadline,
                "{name} never noticed the host off"
            );
            thread::sleep(Duration::from_millis(10));
        }
        assert!(
            station.connections.connected().contains(id),
            "{name} lost its slot"
        );
    }
    thread::sleep(OFF.saturating_sub(left.elapsed()));
    let resumed: Vec<_> = affected
        .iter()
        .map(|(name, id)| {
            assert!(station.delivered(id).is_some(), "{name} was stopped");
            assert_ne!(station.state(name), StateKind::Error, "{name}");
            station.delivered(id).unwrap()
        })
        .collect();
    power(true);
    for ((name, id), delivered) in affected.iter().zip(resumed) {
        station.wait_flowing(id, delivered);
        assert_ne!(station.state(name), StateKind::Error, "{name}");
    }
}

#[test]
fn three_sources_on_different_hosts_feed_three_pipelines_and_each_host_off_affects_only_its_own() {
    let _serial = serial();
    let unit = usb_unit("multi-usb");
    let usb = DeviceId::parse("simulated:sn:SIM-multi-usb").unwrap();
    let mut rtl_server = TestServer::start(rtl_tcp_script()).unwrap();
    let mut spy = Spy::start(SpyServerScript::rtlsdr());
    // A fourth source is configured and never connected: it takes no slot.
    let mut idle_server = TestServer::start(rtl_tcp_script()).unwrap();
    idle_server.stop();
    let rtl = DeviceId::remote(DriverId::RtlTcp, "host-b");
    let spy_id = DeviceId::remote(DriverId::SpyServer, "host-a");
    let idle = DeviceId::remote(DriverId::RtlTcp, "host-c");
    let station = Station::start(
        vec![
            remote("host-a", DriverId::SpyServer, spy.address.port()),
            remote("host-b", DriverId::RtlTcp, rtl_server.port()),
            remote("host-c", DriverId::RtlTcp, idle_server.port()),
        ],
        3,
        &[
            (&usb, usb_settings()),
            (&rtl, rtl_tcp_settings()),
            (&spy_id, spyserver_settings(137_500_000)),
        ],
        &[
            ("usb", instance(&usb, None)),
            ("rtl", instance(&rtl, None)),
            ("spy", instance(&spy_id, None)),
        ],
    );
    for id in [&usb, &rtl, &spy_id] {
        station.wait_flowing(id, 0);
    }
    for name in ["usb", "rtl", "spy"] {
        assert!(station.healthy(name), "{name}: {:?}", station.state(name));
    }
    assert_eq!(station.connections.connected().len(), 3);
    assert_eq!(
        station.connections.connect(&idle),
        Err(ConnectionError::LimitReached { limit: 3 })
    );

    // The rtl_tcp host off and on.
    unaffected_through(&station, &[("usb", &usb), ("spy", &spy_id)], || {
        off_and_on(&station, &[("rtl", &rtl)], |on| {
            if on {
                rtl_server.restart().unwrap();
            } else {
                rtl_server.stop();
            }
        });
    });
    // A reconnecting source kept its slot: the limit still refuses the fourth.
    assert_eq!(
        station.connections.connect(&idle),
        Err(ConnectionError::LimitReached { limit: 3 })
    );

    // The SpyServer host off and on.
    unaffected_through(&station, &[("usb", &usb), ("rtl", &rtl)], || {
        off_and_on(&station, &[("spy", &spy_id)], |on| {
            if on {
                spy.restart();
            } else {
                spy.stop();
            }
        });
    });

    // Both hosts off at once and on again.
    unaffected_through(&station, &[("usb", &usb)], || {
        off_and_on(&station, &[("rtl", &rtl), ("spy", &spy_id)], |on| {
            if on {
                rtl_server.restart().unwrap();
                spy.restart();
            } else {
                rtl_server.stop();
                spy.stop();
            }
        });
    });
    for name in ["usb", "rtl", "spy"] {
        station.wait_healthy(name);
    }
    station.stop();
    simulated::uninstall(unit.descriptor());
}

#[test]
fn an_instance_on_a_spyserver_another_client_controls_follows_the_controller_and_the_others_run() {
    let _serial = serial();
    let rtl_server = TestServer::start(rtl_tcp_script()).unwrap();
    let spy = Spy::start(SpyServerScript::rtlsdr());
    let rtl = DeviceId::remote(DriverId::RtlTcp, "host-b");
    let spy_id = DeviceId::remote(DriverId::SpyServer, "host-a");
    // The station sets the rate and the satellite's frequency while it controls the server.
    let station = Station::start(
        vec![
            remote("host-a", DriverId::SpyServer, spy.address.port()),
            remote("host-b", DriverId::RtlTcp, rtl_server.port()),
        ],
        2,
        &[
            (&rtl, rtl_tcp_settings()),
            (&spy_id, spyserver_settings(SATELLITE_HZ)),
        ],
        &[
            ("rtl", instance(&rtl, None)),
            ("spy", instance(&spy_id, Some(SATELLITE))),
        ],
    );
    station.wait_flowing(&rtl, 0);
    station.wait_flowing(&spy_id, 0);
    let refused = |station: &Station| {
        station.manager.view("spy").is_ok_and(|v| {
            v.state.kind() == StateKind::Error
                && v.last_error
                    .is_some_and(|e| e.code == "pipeline.source_read_only")
        })
    };
    let wait = |what: &str, condition: &dyn Fn() -> bool| {
        let deadline = Instant::now() + WAIT;
        while !condition() {
            assert!(
                Instant::now() < deadline,
                "{what}: {:?}",
                station.manager.views()
            );
            thread::sleep(Duration::from_millis(20));
        }
    };

    unaffected_through(&station, &[("rtl", &rtl)], || {
        // Another client takes control and tunes elsewhere: the instance stops with the code.
        spy.host.set_sync(false, 10, 137_500_000);
        wait("the instance never stopped", &|| refused(&station));
        assert!(station.delivered(&spy_id).is_none());
        let status = station.connections.device_status(&spy_id).unwrap();
        assert!(status.read_only);
        let message = station
            .manager
            .view("spy")
            .unwrap()
            .last_error
            .unwrap()
            .message;
        assert!(
            message.contains("137500000") && message.contains("1694100000"),
            "{message}"
        );
        // It waits: the new attempts are refused while the source is elsewhere.
        thread::sleep(Duration::from_secs(5));
        assert!(refused(&station));
        // A gain change on the satellite's frequency suits it: it starts by itself.
        spy.host.set_sync(false, 12, SATELLITE_HZ);
        wait("the instance never resumed", &|| {
            station.delivered(&spy_id).is_some()
        });
        station.wait_flowing(&spy_id, 0);
        assert!(station.healthy("spy"));
        // A gain change alone does not stop it.
        spy.host.set_sync(false, 14, SATELLITE_HZ);
        thread::sleep(Duration::from_secs(1));
        assert!(station.healthy("spy"));
    });
    station.stop();
}
