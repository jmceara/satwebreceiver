// SPDX-License-Identifier: GPL-3.0-or-later

//! The alerts end to end (task 313): a simulated receiver that feeds a pipeline is lost and comes
//! back, the configuration changes, and every other event-bus source fires and resolves, each
//! alert stored in the history; a lost event is counted and the states are read again. No hardware.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines
)]

#[allow(dead_code)]
#[path = "../src/alerts/mod.rs"]
mod alerts;
#[allow(dead_code)]
#[path = "../src/outbound.rs"]
mod outbound;
#[allow(dead_code)]
#[path = "../src/smtp.rs"]
mod smtp;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use alerts::{AlertService, Feeds, Modules, PipelineStates};
use swr_alert::delivery::{Channel, DeliveryError, Retry};
use swr_alert::{AlertEvent, AlertRecord, RecordKind, Trigger};
use swr_api::{AlertDelivery, TestRefused};
use swr_auth::{SecretStore, SecurityEvent};
use swr_config::{
    AlertCondition, AlertRule, AlertSeverity, AlertSource, Alerts, ConfigManager, Real, Settings,
    SmtpSecurity,
};
use swr_core::{
    DegradationState, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, SampleFormat, Sensitive, Service, ShutdownSignal, StandardState, StateReason,
    StorageLevel, StorageThresholdCrossed, ThreadManager,
};
use swr_device::{
    ConnectionError, ConnectionManager, ConnectionSettings, ConsumerClass, DeviceId, DeviceManager,
    DiscoverySettings, DriverSource, SubscriberSpec,
};
use swr_monitor::{MeasurementSource, Value};
use swr_pipeline::{
    BuildRequest, Command, ExecutionPlan, Pipelines, PlacementPolicy, Reason, StageRegistry,
    StageValues, State, Transition, build, validate,
};
use swr_plugin::{
    CONTRACT_VERSION, CapacityClass, DataKind, Endpoint, LinkCapacity, LinkDescriptor,
    PipelineDescriptor, PortDescriptor, StageDescriptor, Version,
};
use swr_sdr_hal::contract::{
    AgcSetting, Decibels, DeviceSettings, GainLevel, GainMode, Hertz, SamplesPerSecond, StageGain,
};
use swr_sdr_hal::simulated::{self, Pacing, Profile, SimulatedUnit};
use swr_storage::ProductRemoved;
use swr_storage::alerts::{Alert, AlertQuery, AlertState};
use swr_storage::backup::{BackupEvent, BackupKind};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::receptions::{self, NewReception, ReceptionEvent, SourceKind, Statistics};

const PATIENCE: Duration = Duration::from_secs(60);
const RATE: u32 = 250_000;

/// One enabled rule per source, its identifier the name of the source, firing at once, and no
/// repeat, grouping or quiet period.
fn rules(sources: &[AlertSource]) -> Alerts {
    let mut alerts = Alerts::default();
    alerts.noise.repeat_interval_minutes = 0;
    alerts.noise.grouping_seconds = 0;
    alerts.rules = sources
        .iter()
        .map(|source| {
            let condition = source.spec().conditions[0];
            let rule = AlertRule {
                source: *source,
                condition,
                // About two seconds without products; the file accepts minutes from 1.
                threshold: (condition == AlertCondition::Absent).then_some(Real(0.035)),
                for_seconds: 0,
                severity: AlertSeverity::Warning,
                enabled: true,
            };
            (source.name().replace(['.', '_'], "-"), rule)
        })
        .collect();
    alerts
}

/// One sampled metric: its name and the value, or `None` when it cannot be read.
type Measurement = (&'static str, Option<f64>);

struct Bench {
    runtime: tokio::runtime::Runtime,
    configuration: Arc<ConfigManager>,
    connections: ConnectionManager,
    transitions: EventBus<Transition>,
    pipelines: Arc<Mutex<Vec<(String, State)>>>,
    station: Arc<Mutex<StandardState>>,
    storage: EventBus<StorageThresholdCrossed>,
    removed: EventBus<ProductRemoved>,
    receptions: EventBus<ReceptionEvent>,
    security: EventBus<SecurityEvent>,
    backups: EventBus<BackupEvent>,
    measured: Arc<Mutex<Vec<Measurement>>>,
    database: Database,
    credentials: Database,
    threads: ThreadManager,
    shutdown: ShutdownSignal,
    _dir: tempfile::TempDir,
}

impl Bench {
    fn new(alerts: Alerts) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let threads = ThreadManager::new();
        let database = Database::open_config(
            &swr_config::Database::default(),
            dir.path(),
            DatabaseOptions::default(),
            &threads,
            EventBus::new(),
        );
        assert_eq!(database.state(), StandardState::Running);
        let credentials = Database::open_credentials(
            &swr_config::Database::default(),
            dir.path(),
            DatabaseOptions::default(),
            &threads,
            EventBus::new(),
        );
        let devices = DeviceManager::new(
            DriverSource::registry(),
            DiscoverySettings {
                simulated_devices_enabled: true,
                ..DiscoverySettings::default()
            },
            EventBus::new(),
        );
        let settings = Settings {
            alerts,
            ..Settings::default()
        };
        Self {
            runtime: tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_time()
                .build()
                .unwrap(),
            configuration: Arc::new(ConfigManager::new(settings, EventBus::new())),
            connections: ConnectionManager::new(devices, ConnectionSettings::default(), None),
            transitions: EventBus::new(),
            pipelines: Arc::default(),
            station: Arc::new(Mutex::new(StandardState::Running)),
            storage: EventBus::new(),
            removed: EventBus::new(),
            receptions: EventBus::new(),
            security: EventBus::new(),
            backups: EventBus::new(),
            measured: Arc::default(),
            database,
            credentials,
            threads,
            shutdown: ShutdownSignal::new(),
            _dir: dir,
        }
    }

    /// The service over the buses of the bench, not started. The states of the pipelines come
    /// from `states`, or from the list of the bench.
    fn service(&self, states: Option<PipelineStates>) -> AlertService {
        let list = Arc::clone(&self.pipelines);
        let station = Arc::clone(&self.station);
        let measured = Arc::clone(&self.measured);
        AlertService::new(
            Feeds::subscribe(Modules {
                configuration: &self.configuration,
                connections: &self.connections,
                transitions: &self.transitions,
                pipelines: states.unwrap_or_else(|| Box::new(move || list.lock().unwrap().clone())),
                station: Box::new(move || station.lock().unwrap().clone()),
                storage: &self.storage,
                removed: Some(&self.removed),
                receptions: &self.receptions,
                security: Some(&self.security),
                backups: Some(&self.backups),
                measurements: Box::new(move || measured.lock().unwrap().clone()),
                load: DegradationState::default(),
            }),
            self.database.clone(),
            SecretStore::new(self.credentials.clone()),
            Retry {
                waits: vec![Duration::from_millis(50); 2],
            },
            self.threads.clone(),
        )
    }

    fn start(&self, service: &mut AlertService) {
        let _inside = self.runtime.enter();
        service.start(self.shutdown.clone()).unwrap();
    }

    fn stop(&self, mut service: AlertService) {
        self.shutdown.trigger();
        service.stop();
    }

    fn history(&self, source: AlertSource) -> Vec<Alert> {
        let query = AlertQuery {
            source: Some(source.name().to_owned()),
            limit: 100,
            ..AlertQuery::default()
        };
        self.runtime
            .block_on(swr_storage::alerts::list(&self.database, &query))
            .unwrap()
            .items
    }

    /// Waits until the last alert of `source` is stored in `state`.
    fn wait(&self, source: AlertSource, state: AlertState) -> Alert {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let rows = self.history(source);
            if let Some(row) = rows.first()
                && row.state == state
            {
                return row.clone();
            }
            assert!(
                Instant::now() < deadline,
                "{} never {state:?}: {rows:?}",
                source.name()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn set_alerts(&self, alerts: Alerts) {
        let snapshot = self.configuration.snapshot();
        let settings = Settings {
            alerts,
            ..snapshot.settings().clone()
        };
        self.configuration
            .apply(snapshot.revision(), settings)
            .unwrap();
    }
}

fn metric(service: &AlertService, name: &str) -> i64 {
    let readings = service.metrics().sample().unwrap();
    match readings.iter().find(|r| r.name == name).unwrap().value {
        Some(Value::Integer(value)) => i64::try_from(value).unwrap(),
        ref other => panic!("{other:?}"),
    }
}

/// A pipeline of one catalog stage on the processing subscription of its device.
fn pipeline(connections: &ConnectionManager, threads: ThreadManager) -> Pipelines {
    let source = connections.clone();
    Pipelines::new(
        threads,
        Arc::new(move |device: &str| {
            let source = source.clone();
            let device = device.to_owned();
            Box::new(move || {
                let id = DeviceId::parse(&device).unwrap();
                let spec = SubscriberSpec::new("pipeline", ConsumerClass::Processing, 8);
                let receiver = source
                    .subscribe(&id, &spec)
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

#[test]
fn a_lost_receiver_raises_alerts_that_end_when_it_returns() {
    let sources = [
        AlertSource::DeviceDisconnected,
        AlertSource::PipelineWarning,
    ];
    let mut bench = Bench::new(rules(&sources));
    let unit = simulated::install(SimulatedUnit {
        pacing: Pacing::RealTime,
        ..SimulatedUnit::new("alerts", Profile::Minimal)
    })
    .unwrap();
    let id = DeviceId::parse("simulated:sn:SIM-alerts").unwrap();
    bench.connections.devices().scan_now();
    bench.connections.connect(&id).unwrap();
    let settings = DeviceSettings {
        frequency: Hertz(100_000_000),
        sample_rate: SamplesPerSecond(u64::from(RATE)),
        bandwidth: None,
        gain: GainMode::Stages(vec![StageGain {
            stage: "tuner".to_owned(),
            level: GainLevel::Decibels(Decibels(20.0)),
        }]),
        agc: AgcSetting::Off,
        bias_tee: false,
        format: SampleFormat::Cu8,
        device_settings: Vec::new(),
    };
    bench.connections.configure(&id, &settings).unwrap();

    let platform = Platform::from_description(
        PlatformDescription::from_identification(PlatformInfo::detect(), OsFamily::Linux),
        &ProfileOverrides::new(),
    );
    let pipelines = pipeline(&bench.connections, bench.threads.clone());
    bench.transitions = pipelines.events();
    let graph = validate(&PipelineDescriptor {
        id: "alerts-test".to_owned(),
        name: "Alerts test".to_owned(),
        version: Version::new(1, 0, 0),
        contract_version: CONTRACT_VERSION,
        stages: vec![StageDescriptor {
            id: "convert".to_owned(),
            kind: "engine.convert".to_owned(),
            inputs: vec![PortDescriptor::new("in", DataKind::Iq)],
            outputs: Vec::new(),
        }],
        links: vec![LinkDescriptor::new(
            Endpoint::Source,
            Endpoint::stage("convert", "in"),
            LinkCapacity::Class(CapacityClass::Processing),
        )],
    })
    .unwrap_or_else(|e| panic!("{:?}", e.issues()));
    let request = BuildRequest {
        graph: &graph,
        values: &StageValues::new(),
        profile: platform.profile(),
        source_rate: f64::from(RATE),
    };
    let instance = build(&request, &StageRegistry::with_catalog()).unwrap();
    let placement = PlacementPolicy::from_profile(platform.profile());
    let plan = ExecutionPlan::new(&graph, platform.profile(), placement);
    let controller = Arc::new(
        pipelines
            .create(id.as_str(), instance, plan, None, None)
            .unwrap(),
    );
    let states = {
        let controller = Arc::clone(&controller);
        let name = id.to_string();
        move || vec![(name.clone(), controller.state().state)]
    };
    let mut service = bench.service(Some(Box::new(states)));
    let records = service.events().subscribe(64);
    bench.start(&mut service);
    controller
        .execute_blocking(Command::Start, PATIENCE)
        .unwrap();
    let deadline = Instant::now() + PATIENCE;
    while controller.state().state != State::Running {
        assert!(Instant::now() < deadline, "{:?}", controller.state());
        std::thread::sleep(Duration::from_millis(20));
    }

    // It cannot be opened again until the fault is cleared.
    unit.faults().set_busy_on_open(true);
    unit.faults().disconnect();
    let lost = bench.wait(AlertSource::DeviceDisconnected, AlertState::Active);
    assert_eq!(lost.subjects, [id.to_string()]);
    bench.wait(AlertSource::PipelineWarning, AlertState::Active);

    unit.faults().clear();
    let back = bench.wait(AlertSource::DeviceDisconnected, AlertState::Resolved);
    assert_eq!(back.id, lost.id);
    assert!(back.ended.unwrap() >= back.raised);
    bench.wait(AlertSource::PipelineWarning, AlertState::Resolved);
    // The bus carries the same alert, for the API and the delivery channels.
    let first = records.try_recv().unwrap().event;
    assert!(!first.id.is_empty());

    bench.stop(service);
    let _ = pipelines.shutdown_all(Duration::from_secs(10));
    bench.connections.shutdown(Duration::from_secs(10));
    simulated::uninstall(unit.descriptor());
}

#[test]
fn every_other_event_source_fires_and_resolves() {
    let sources = [
        AlertSource::ModuleWarning,
        AlertSource::ModuleError,
        AlertSource::PipelineError,
        AlertSource::PipelineLockLost,
        AlertSource::ProductsReceived,
        AlertSource::StorageLowSpace,
        AlertSource::StorageCriticalSpace,
        AlertSource::StorageRetentionExecuted,
    ];
    let bench = Bench::new(rules(&sources));
    let mut service = bench.service(None);
    bench.start(&mut service);
    let set = |name: &str, state: State| {
        *bench.pipelines.lock().unwrap() = vec![(name.to_owned(), state.clone())];
        bench.transitions.publish(Transition {
            pipeline: Arc::from(name),
            stage: None,
            sequence: 1,
            previous: State::Running,
            next: state,
            time: SystemTime::now(),
        });
    };

    *bench.station.lock().unwrap() = StandardState::Error(StateReason::new("test.failed", "text"));
    let row = bench.wait(AlertSource::ModuleError, AlertState::Active);
    assert_eq!(row.subjects, ["test.failed"]);
    bench.wait(AlertSource::ModuleWarning, AlertState::Active);
    *bench.station.lock().unwrap() = StandardState::Running;
    bench.wait(AlertSource::ModuleError, AlertState::Resolved);
    bench.wait(AlertSource::ModuleWarning, AlertState::Resolved);

    let (code, key) = swr_pipeline::reasons::LOCK_LOST;
    set("goes", State::Warning(Reason::new(code, key)));
    bench.wait(AlertSource::PipelineLockLost, AlertState::Active);
    set(
        "goes",
        State::Error(Reason::new("pipeline.stage_panicked", "k")),
    );
    bench.wait(AlertSource::PipelineLockLost, AlertState::Resolved);
    bench.wait(AlertSource::PipelineError, AlertState::Active);
    set("goes", State::Running);
    bench.wait(AlertSource::PipelineError, AlertState::Resolved);

    // The pipeline runs and nothing arrives; then the statistics of its reception count a file.
    let row = bench.wait(AlertSource::ProductsReceived, AlertState::Active);
    assert_eq!(row.condition, "absent");
    let reception = NewReception {
        id: "r1".to_owned(),
        instance: "goes".to_owned(),
        started: SystemTime::now(),
        satellite: None,
        satellite_version: None,
        plugin: "test".to_owned(),
        plugin_version: None,
        pipeline: "test".to_owned(),
        pipeline_version: None,
        source_kind: SourceKind::Device,
        source_id: "simulated:sn:1".to_owned(),
        source_model: None,
        source_serial: None,
        frequency_hz: None,
        sample_rate_hz: None,
        pass: None,
    };
    receptions::open_blocking(&bench.database, &reception).unwrap();
    let checkpoint = |files: u64| {
        let statistics = Statistics {
            files_reconstructed: Some(files),
            ..Statistics::default()
        };
        let now = SystemTime::now();
        receptions::checkpoint_blocking(&bench.database, "r1", now, &statistics).unwrap();
        bench.receptions.publish(ReceptionEvent::Checkpointed {
            id: "r1".to_owned(),
        });
    };
    checkpoint(0);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        bench.history(AlertSource::ProductsReceived)[0].state,
        AlertState::Active
    );
    checkpoint(1);
    bench.wait(AlertSource::ProductsReceived, AlertState::Resolved);
    set("goes", State::Stopped);

    let level = |from, to| StorageThresholdCrossed::new("/data", from, to, 91.0, 1 << 30);
    bench
        .storage
        .publish(level(StorageLevel::Normal, StorageLevel::Error));
    bench.wait(AlertSource::StorageCriticalSpace, AlertState::Active);
    bench.wait(AlertSource::StorageLowSpace, AlertState::Active);
    bench
        .storage
        .publish(level(StorageLevel::Error, StorageLevel::Warning));
    bench.wait(AlertSource::StorageCriticalSpace, AlertState::Resolved);
    bench.wait(AlertSource::StorageLowSpace, AlertState::Active);
    bench
        .storage
        .publish(level(StorageLevel::Warning, StorageLevel::Normal));
    bench.wait(AlertSource::StorageLowSpace, AlertState::Resolved);

    bench.removed.publish(ProductRemoved {
        id: "p1".to_owned(),
    });
    let row = bench.wait(AlertSource::StorageRetentionExecuted, AlertState::Resolved);
    assert_eq!(row.occurrences, 1);
    assert_eq!(metric(&service, "alerts.active"), 0);
    assert!(metric(&service, "alerts.raised") >= 8);
    assert_eq!(metric(&service, "alerts.events_lost"), 0);
    assert_eq!(metric(&service, "alerts.records_failed"), 0);
    bench.stop(service);
}

#[test]
fn a_configuration_change_fires_and_new_rules_see_the_states_there_are() {
    let bench = Bench::new(rules(&[AlertSource::ConfigurationChanged]));
    let mut service = bench.service(None);
    let failed = State::Error(Reason::new("pipeline.stage_panicked", "k"));
    *bench.pipelines.lock().unwrap() = vec![("goes".to_owned(), failed)];
    bench.start(&mut service);
    bench.storage.publish(StorageThresholdCrossed::new(
        "/data",
        StorageLevel::Normal,
        StorageLevel::Warning,
        91.0,
        1 << 30,
    ));
    std::thread::sleep(Duration::from_millis(1_500));
    assert!(bench.history(AlertSource::PipelineError).is_empty());

    // Without a restart, and without any new event of the pipeline or the volume.
    bench.set_alerts(rules(&[
        AlertSource::ConfigurationChanged,
        AlertSource::PipelineError,
        AlertSource::StorageLowSpace,
    ]));
    let row = bench.wait(AlertSource::ConfigurationChanged, AlertState::Resolved);
    assert_eq!(row.subjects, ["alerts"]);
    bench.wait(AlertSource::PipelineError, AlertState::Active);
    bench.wait(AlertSource::StorageLowSpace, AlertState::Active);

    // A rule that leaves withdraws its alert.
    bench.set_alerts(rules(&[AlertSource::StorageLowSpace]));
    bench.wait(AlertSource::PipelineError, AlertState::Withdrawn);
    bench.wait(AlertSource::StorageLowSpace, AlertState::Active);
    bench.stop(service);
}

#[test]
fn a_full_queue_is_counted_and_the_states_are_read_again() {
    let bench = Bench::new(rules(&[AlertSource::PipelineError]));
    let mut service = bench.service(None);
    // The evaluation has not started: its queue keeps the last events, all of another pipeline.
    let failed = State::Error(Reason::new("pipeline.stage_panicked", "k"));
    *bench.pipelines.lock().unwrap() = vec![("goes".to_owned(), failed.clone())];
    for sequence in 1..=300 {
        let (name, next) = if sequence == 1 {
            ("goes", failed.clone())
        } else {
            ("other", State::Running)
        };
        bench.transitions.publish(Transition {
            pipeline: Arc::from(name),
            stage: None,
            sequence,
            previous: State::Running,
            next,
            time: SystemTime::now(),
        });
    }
    bench.start(&mut service);
    let row = bench.wait(AlertSource::PipelineError, AlertState::Active);
    assert_eq!(row.subjects, ["goes"]);
    assert_eq!(metric(&service, "alerts.events_lost"), 300 - 256);
    bench.stop(service);
}

#[test]
fn the_sampled_security_and_backup_sources_fire_and_resolve_in_the_history() {
    let sources = [
        AlertSource::SystemTemperature,
        AlertSource::SecuritySignInFailed,
        AlertSource::SecurityLockout,
        AlertSource::BackupFailed,
    ];
    let mut alerts = rules(&sources);
    for rule in alerts.rules.values_mut() {
        if rule.condition == AlertCondition::Above {
            rule.threshold = Some(Real(5.0));
        }
    }
    let bench = Bench::new(alerts);
    *bench.measured.lock().unwrap() = vec![("temperature.cpu_celsius", Some(40.0))];
    let mut service = bench.service(None);
    bench.start(&mut service);

    // The monitor is read at a bounded rate, and a rule on a temperature that is too high fires.
    *bench.measured.lock().unwrap() = vec![("temperature.cpu_celsius", Some(85.0))];
    bench.wait(AlertSource::SystemTemperature, AlertState::Active);
    *bench.measured.lock().unwrap() = vec![("temperature.cpu_celsius", Some(1.0))];
    bench.wait(AlertSource::SystemTemperature, AlertState::Resolved);

    for _ in 0..8 {
        bench.security.publish(SecurityEvent::SignInFailed {
            client: "192.0.2.7".to_owned(),
            user: Some("admin".to_owned()),
        });
    }
    let row = bench.wait(AlertSource::SecuritySignInFailed, AlertState::Active);
    assert_eq!(row.subjects, ["192.0.2.7"]);
    assert!(
        !format!("{row:?}").contains("admin"),
        "the name is not part of the alert"
    );
    bench.security.publish(SecurityEvent::Lockout {
        client: "192.0.2.7".to_owned(),
    });
    bench.wait(AlertSource::SecurityLockout, AlertState::Resolved);

    bench.backups.publish(BackupEvent::Postponed);
    bench.backups.publish(BackupEvent::CreateFailed {
        kind: BackupKind::Automatic,
        code: "backup.failed",
    });
    let row = bench.wait(AlertSource::BackupFailed, AlertState::Resolved);
    assert_eq!(row.subjects, ["automatic"]);
    assert_eq!(row.occurrences, 1);
    assert_eq!(metric(&service, "alerts.events_lost"), 0);
    bench.stop(service);
}

// ---- the delivery channels (task 318) ------------------------------------------------------------

const SECRET: &str = "Bearer canary-secret-81c2";

/// A receiver of webhooks on this computer that answers every request with `reply`.
struct Receiver {
    url: String,
    requests: Arc<Mutex<Vec<String>>>,
}

impl Receiver {
    fn start(reply: &'static str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/canary-path", listener.local_addr().unwrap());
        let requests: Arc<Mutex<Vec<String>>> = Arc::default();
        let seen = Arc::clone(&requests);
        std::thread::spawn(move || {
            while let Ok((mut stream, _)) = listener.accept() {
                let mut text = String::new();
                let mut buffer = [0_u8; 4096];
                // The body is one JSON object: its last byte ends the request.
                while !text.trim_end().ends_with('}') {
                    match stream.read(&mut buffer) {
                        Ok(read) if read > 0 => {
                            text.push_str(&String::from_utf8_lossy(&buffer[..read]));
                        }
                        _ => break,
                    }
                }
                seen.lock().unwrap().push(text);
                let _ = write!(
                    stream,
                    "HTTP/1.1 {reply}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
            }
        });
        Self { url, requests }
    }

    fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }

    fn body(&self, index: usize) -> serde_json::Value {
        let requests = self.requests.lock().unwrap();
        serde_json::from_str(requests[index].split_once("\r\n\r\n").unwrap().1).unwrap()
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !done() {
        assert!(Instant::now() < deadline, "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn webhook(sources: &[AlertSource], url: &str, enabled: bool) -> Alerts {
    let mut alerts = rules(sources);
    let webhook = &mut alerts.channels.webhook;
    webhook.enabled = enabled;
    webhook.url = Some(url.to_owned());
    webhook.allow_private = true;
    alerts
}

/// The files of the log of this test binary.
fn logs() -> &'static std::path::Path {
    static LOGS: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    LOGS.get_or_init(|| {
        let directory = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("alerts-logs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        let handle = swr_logging::init(swr_logging::LogSettings {
            level: tracing::Level::TRACE,
            console: false,
            directory: Some(directory.clone()),
            ..swr_logging::LogSettings::default()
        })
        .unwrap();
        // The log lives as long as the tests.
        std::mem::forget(handle);
        directory
    })
}

fn log_text() -> String {
    std::fs::read_dir(logs())
        .unwrap()
        .filter_map(|entry| std::fs::read(entry.unwrap().path()).ok())
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .collect()
}

#[test]
fn a_webhook_gets_a_test_and_a_real_alert_and_its_secret_is_nowhere_else() {
    logs();
    let receiver = Receiver::start("204 No Content");
    let sources = [AlertSource::StorageLowSpace, AlertSource::SecurityLockout];
    // A channel is off until it is turned on, but its saved destination can be tested.
    let bench = Bench::new(webhook(&sources, &receiver.url, false));
    let mut service = bench.service(None);
    let delivery = service.delivery();
    bench.start(&mut service);
    delivery
        .set_secret(Channel::Webhook, Some(Sensitive::new(SECRET.to_owned())))
        .unwrap();
    bench.storage.publish(StorageThresholdCrossed::new(
        "data",
        StorageLevel::Normal,
        StorageLevel::Warning,
        85.0,
        1_000,
    ));
    bench.wait(AlertSource::StorageLowSpace, AlertState::Active);
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(
        receiver.count(),
        0,
        "nothing is sent while the channel is off"
    );

    let outcome = delivery.test(Channel::Webhook).unwrap();
    assert_eq!(
        (outcome.error, outcome.test, outcome.attempts),
        (None, true, 1)
    );
    let body = receiver.body(0);
    assert_eq!(
        (&body["event"], &body["test"]),
        (&"test".into(), &true.into())
    );
    assert!(body["alert"].is_null());
    let request = receiver.requests.lock().unwrap()[0].to_ascii_lowercase();
    assert!(request.contains(&format!(
        "authorization: {}\r\n",
        SECRET.to_ascii_lowercase()
    )));

    bench.set_alerts(webhook(&sources, &receiver.url, true));
    bench.security.publish(SecurityEvent::Lockout {
        client: "203.0.113.9".into(),
    });
    until("the alert", || receiver.count() >= 2);
    let body = receiver.body(1);
    assert_eq!(
        (&body["event"], &body["test"]),
        (&"raised".into(), &false.into())
    );
    assert_eq!(body["alert"]["source"], "security.lockout");
    assert_eq!(body["alert"]["subjects"][0], "203.0.113.9");
    assert_eq!(body["alert"]["severity"], "warning");
    until("the counters", || {
        delivery.status(Channel::Webhook).delivered >= 1
    });
    let status = delivery.status(Channel::Webhook);
    assert_eq!(
        (status.enabled, status.secret_set, status.failed),
        (true, Some(true), 0)
    );
    assert!(metric(&service, "alerts.delivered") >= 1);

    // The secret is in the credential store and nowhere else.
    let snapshot = bench.configuration.snapshot();
    let document = snapshot.settings().to_value().unwrap().to_string();
    assert!(!document.contains("canary-secret"));
    assert!(!format!("{status:?}").contains("canary"));
    until("the log", || log_text().contains("alert delivered"));
    let text = log_text();
    assert!(!text.contains("canary-secret") && !text.contains("canary-path"));

    delivery.set_secret(Channel::Webhook, None).unwrap();
    assert_eq!(delivery.status(Channel::Webhook).secret_set, Some(false));
    bench.stop(service);
}

#[test]
fn a_dead_endpoint_ends_in_a_bounded_failure_that_is_an_alert_of_its_own_without_a_loop() {
    logs();
    let receiver = Receiver::start("503 Service Unavailable");
    let sources = [
        AlertSource::SecurityLockout,
        AlertSource::AlertDeliveryFailed,
    ];
    let bench = Bench::new(webhook(&sources[..], &receiver.url, true));
    let mut service = bench.service(None);
    let delivery = service.delivery();
    bench.start(&mut service);
    bench.security.publish(SecurityEvent::Lockout {
        client: "203.0.113.9".into(),
    });
    // Raised and resolved: two messages of three attempts each.
    until("the failures", || {
        delivery.status(Channel::Webhook).failed == 2
    });
    assert_eq!(receiver.count(), 6);
    let last = delivery.status(Channel::Webhook).last.unwrap();
    assert_eq!(
        (last.error, last.attempts, last.test),
        (Some(DeliveryError::ServerFailed(503)), 3, false)
    );
    let row = bench.wait(AlertSource::AlertDeliveryFailed, AlertState::Resolved);
    assert_eq!(row.subjects, ["webhook"]);
    // That alert never goes through the channel that failed.
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(receiver.count(), 6);
    assert_eq!(metric(&service, "alerts.deliveries_failed"), 2);
    assert!(!log_text().contains("canary-path"));
    bench.stop(service);
}

#[test]
fn a_destination_inside_needs_permission_and_a_test_needs_a_destination() {
    let receiver = Receiver::start("200 OK");
    let mut alerts = webhook(&[], &receiver.url, true);
    alerts.channels.webhook.allow_private = false;
    let bench = Bench::new(alerts.clone());
    let service = bench.service(None);
    let delivery = service.delivery();
    let outcome = delivery.test(Channel::Webhook).unwrap();
    assert_eq!(outcome.error, Some(DeliveryError::DestinationRefused));
    alerts.channels.webhook.enabled = false;
    alerts.channels.webhook.url = None;
    bench.set_alerts(alerts);
    assert_eq!(
        delivery.test(Channel::Webhook),
        Err(TestRefused::NotConfigured)
    );
    assert_eq!(receiver.count(), 0);
}

#[test]
fn a_full_queue_of_a_channel_loses_the_oldest_records_and_counts_them() {
    let receiver = Receiver::start("200 OK");
    let bench = Bench::new(webhook(&[], &receiver.url, true));
    let mut service = bench.service(None);
    let delivery = service.delivery();
    let bus = service.events();
    let now = SystemTime::now();
    for n in 0..100_u64 {
        bus.publish(AlertEvent {
            id: Arc::from(format!("run-{n}")),
            record: AlertRecord {
                alert: n,
                kind: RecordKind::Raised,
                rule: Arc::from("cpu"),
                source: AlertSource::SystemCpu,
                trigger: Trigger::Above(90.0),
                // The least severe ones are not for this channel.
                severity: if n % 2 == 0 {
                    AlertSeverity::Warning
                } else {
                    AlertSeverity::Information
                },
                subjects: vec![Arc::from("station")],
                subject_count: 1,
                value: Some(95.0),
                occurrences: 0,
                since: now,
                raised: now,
                resolved: None,
                at: now,
            },
        });
    }
    bench.start(&mut service);
    until("the deliveries", || {
        delivery.status(Channel::Webhook).delivered == 32
    });
    assert_eq!(receiver.body(0)["alert"]["id"], "run-36");
    assert_eq!(delivery.status(Channel::Webhook).dropped, 100 - 64);
    // Every channel has its own queue that lost the same records.
    assert_eq!(metric(&service, "alerts.deliveries_dropped"), 4 * 36);
    bench.stop(service);
}

// ---- the Telegram channel (task 320) -------------------------------------------------------------

const TOKEN: &str = "123456:CANARY-token-77";
const CHAT: &str = "-1001234567890";

/// A stand-in of the Bot API on this computer: answers the requests with `replies` in order, the
/// last one for every later request, and keeps the path, the body and the time of each.
struct BotApi {
    base: String,
    requests: Arc<Mutex<Vec<(String, String, Instant)>>>,
}

impl BotApi {
    fn start(replies: &[(&'static str, &'static str)]) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let requests: Arc<Mutex<Vec<(String, String, Instant)>>> = Arc::default();
        let seen = Arc::clone(&requests);
        let replies = replies.to_vec();
        std::thread::spawn(move || {
            let mut served = 0;
            while let Ok((mut stream, _)) = listener.accept() {
                let mut text = String::new();
                let mut buffer = [0_u8; 4096];
                while !text.trim_end().ends_with('}') {
                    match stream.read(&mut buffer) {
                        Ok(read) if read > 0 => {
                            text.push_str(&String::from_utf8_lossy(&buffer[..read]));
                        }
                        _ => break,
                    }
                }
                let path = text
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or_default()
                    .to_owned();
                let body = text
                    .split_once("\r\n\r\n")
                    .map_or("", |(_, b)| b)
                    .to_owned();
                seen.lock().unwrap().push((path, body, Instant::now()));
                let (status, answer) = replies[served.min(replies.len() - 1)];
                served += 1;
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                );
            }
        });
        Self { base, requests }
    }

    fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

fn telegram(sources: &[AlertSource], enabled: bool) -> Alerts {
    let mut alerts = rules(sources);
    alerts.channels.telegram.enabled = enabled;
    alerts.channels.telegram.chat_id = Some(CHAT.to_owned());
    alerts
}

const OK: (&str, &str) = ("200 OK", r#"{"ok":true,"result":{}}"#);

#[test]
fn a_telegram_message_reaches_the_stand_in_and_the_token_is_nowhere_else() {
    logs();
    let api = BotApi::start(&[OK]);
    let bench = Bench::new(telegram(&[AlertSource::SecurityLockout], true));
    let mut service = bench.service(None);
    let delivery = service.delivery();
    delivery.use_telegram_api(&api.base);
    bench.start(&mut service);
    // Without a token nothing can be sent, and the test says so.
    let outcome = delivery.test(Channel::Telegram).unwrap();
    assert_eq!(outcome.error, Some(DeliveryError::NotConfigured));
    assert_eq!(api.count(), 0);
    delivery
        .set_secret(Channel::Telegram, Some(Sensitive::new(TOKEN.to_owned())))
        .unwrap();

    let outcome = delivery.test(Channel::Telegram).unwrap();
    assert_eq!(
        (outcome.error, outcome.test, outcome.attempts),
        (None, true, 1)
    );
    {
        let requests = api.requests.lock().unwrap();
        assert_eq!(requests[0].0, format!("/bot{TOKEN}/sendMessage"));
        let body: serde_json::Value = serde_json::from_str(&requests[0].1).unwrap();
        assert_eq!(body["chat_id"], CHAT);
        assert_eq!(body["text"], "SatWebReceiver: alerts test message.");
    }

    bench.security.publish(SecurityEvent::Lockout {
        client: "203.0.113.9".into(),
    });
    until("the alert", || api.count() >= 2);
    let body: serde_json::Value = serde_json::from_str(&api.requests.lock().unwrap()[1].1).unwrap();
    let text = body["text"].as_str().unwrap();
    assert!(text.starts_with("Alert raised (warning)\nRule: "), "{text}");
    assert!(text.contains("security.lockout") && text.contains("203.0.113.9"));
    until("the counters", || {
        delivery.status(Channel::Telegram).delivered >= 1
    });
    let status = delivery.status(Channel::Telegram);
    assert_eq!(
        (status.enabled, status.configured, status.secret_set),
        (true, true, Some(true))
    );
    assert_eq!(delivery.status(Channel::Webhook).delivered, 0);

    let snapshot = bench.configuration.snapshot();
    assert!(
        !snapshot
            .settings()
            .to_value()
            .unwrap()
            .to_string()
            .contains("CANARY")
    );
    assert!(!format!("{status:?}").contains("CANARY"));
    until("the log", || log_text().contains("alert delivered"));
    assert!(!log_text().contains("CANARY"));
    delivery.set_secret(Channel::Telegram, None).unwrap();
    assert_eq!(delivery.status(Channel::Telegram).secret_set, Some(false));
    bench.stop(service);
}

#[test]
fn a_telegram_flood_control_answer_is_waited_for_and_an_invalid_token_is_reported() {
    logs();
    // A delivery waits at least what the server asked, instead of the 50 ms of the bench.
    let api = BotApi::start(&[
        (
            "429 Too Many Requests",
            r#"{"ok":false,"error_code":429,"description":"Too Many Requests: retry after 1","parameters":{"retry_after":1}}"#,
        ),
        OK,
    ]);
    let bench = Bench::new(telegram(&[AlertSource::SecurityLockout], true));
    let mut service = bench.service(None);
    let delivery = service.delivery();
    delivery.use_telegram_api(&api.base);
    delivery
        .set_secret(Channel::Telegram, Some(Sensitive::new(TOKEN.to_owned())))
        .unwrap();
    bench.start(&mut service);
    bench.security.publish(SecurityEvent::Lockout {
        client: "203.0.113.9".into(),
    });
    // The alert is raised and then resolved: the first message is tried again after the wait.
    until("the delivery", || {
        delivery.status(Channel::Telegram).delivered >= 1
    });
    {
        let requests = api.requests.lock().unwrap();
        assert!(requests.len() >= 2);
        assert!(requests[1].2 - requests[0].2 >= Duration::from_millis(950));
    }
    assert_eq!(delivery.status(Channel::Telegram).failed, 0);
    bench.stop(service);

    // A test is one attempt: the refusal is a temporary failure, shown with its status.
    let busy = BotApi::start(&[(
        "429 Too Many Requests",
        r#"{"ok":false,"error_code":429,"parameters":{"retry_after":1}}"#,
    )]);
    let bench = Bench::new(telegram(&[], true));
    let service = bench.service(None);
    let delivery = service.delivery();
    delivery.use_telegram_api(&busy.base);
    delivery
        .set_secret(Channel::Telegram, Some(Sensitive::new(TOKEN.to_owned())))
        .unwrap();
    let outcome = delivery.test(Channel::Telegram).unwrap();
    assert_eq!(outcome.error, Some(DeliveryError::ServerFailed(429)));

    // An invalid token is final at once and reported with the status, never with the token.
    let invalid = BotApi::start(&[(
        "401 Unauthorized",
        r#"{"ok":false,"error_code":401,"description":"Unauthorized"}"#,
    )]);
    let bench = Bench::new(telegram(&[], true));
    let service = bench.service(None);
    let delivery = service.delivery();
    delivery.use_telegram_api(&invalid.base);
    delivery
        .set_secret(Channel::Telegram, Some(Sensitive::new(TOKEN.to_owned())))
        .unwrap();
    let outcome = delivery.test(Channel::Telegram).unwrap();
    assert_eq!(outcome.error, Some(DeliveryError::Rejected(401)));
    assert_eq!(outcome.error.unwrap().code(), "rejected");
    assert_eq!(invalid.count(), 1);
    assert!(!log_text().contains("CANARY"));
}

// ---- the ntfy channel (task 321) -----------------------------------------------------------------

const NTFY_TOKEN: &str = "tk_CANARY-ntfy-token-55";
const TOPIC: &str = "station_alerts-7";

/// A stand-in of an ntfy server on this computer: the first line, the headers (lowercase names) and
/// the body of each request, answered with `status` (one line) and an empty JSON object.
/// One request seen by the ntfy test server: path, headers and body.
type NtfyRequest = (String, std::collections::HashMap<String, String>, String);

struct NtfyServer {
    base: String,
    requests: Arc<Mutex<Vec<NtfyRequest>>>,
}

impl NtfyServer {
    fn start(status: &'static str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/prefix", listener.local_addr().unwrap());
        let requests: Arc<Mutex<Vec<_>>> = Arc::default();
        let seen = Arc::clone(&requests);
        std::thread::spawn(move || {
            while let Ok((mut stream, _)) = listener.accept() {
                let mut data = Vec::new();
                let mut buffer = [0_u8; 4096];
                let (head, length) = loop {
                    let read = stream.read(&mut buffer).unwrap_or(0);
                    if read == 0 {
                        break (String::new(), 0);
                    }
                    data.extend_from_slice(&buffer[..read]);
                    let text = String::from_utf8_lossy(&data).into_owned();
                    if let Some((head, _)) = text.split_once("\r\n\r\n") {
                        let length = head
                            .lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse().unwrap_or(0))
                            })
                            .unwrap_or(0);
                        break (head.to_owned(), length);
                    }
                };
                let start = data
                    .windows(4)
                    .position(|w| w == b"\r\n\r\n")
                    .map_or(data.len(), |p| p + 4);
                while data.len() < start + length {
                    match stream.read(&mut buffer) {
                        Ok(read) if read > 0 => data.extend_from_slice(&buffer[..read]),
                        _ => break,
                    }
                }
                let body = String::from_utf8_lossy(&data[start.min(data.len())..]).into_owned();
                let mut lines = head.lines();
                let first = lines.next().unwrap_or_default().to_owned();
                let headers = lines
                    .filter_map(|l| l.split_once(':'))
                    .map(|(n, v)| (n.to_ascii_lowercase(), v.trim().to_owned()))
                    .collect();
                seen.lock().unwrap().push((first, headers, body));
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
                );
            }
        });
        Self { base, requests }
    }

    fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

fn ntfy(sources: &[AlertSource], base: &str) -> Alerts {
    let mut alerts = rules(sources);
    alerts.channels.ntfy.enabled = true;
    alerts.channels.ntfy.url = Some(base.to_owned());
    alerts.channels.ntfy.topic = Some(TOPIC.to_owned());
    alerts.channels.ntfy.allow_private = true;
    alerts
}

#[test]
fn an_ntfy_notification_reaches_the_stand_in_with_priority_title_and_token_and_the_token_is_nowhere_else()
 {
    logs();
    let server = NtfyServer::start("200 OK");
    let bench = Bench::new(ntfy(&[AlertSource::SecurityLockout], &server.base));
    let mut service = bench.service(None);
    let delivery = service.delivery();
    bench.start(&mut service);

    // No token is needed for a public topic: the request carries no credential.
    let outcome = delivery.test(Channel::Ntfy).unwrap();
    assert_eq!(
        (outcome.error, outcome.test, outcome.attempts),
        (None, true, 1)
    );
    {
        let requests = server.requests.lock().unwrap();
        let (line, headers, body) = &requests[0];
        assert_eq!(line, &format!("POST /prefix/{TOPIC} HTTP/1.1"));
        assert_eq!(headers["x-title"], "SatWebReceiver: test");
        assert_eq!(headers["x-priority"], "3");
        assert!(!headers.contains_key("authorization"));
        assert_eq!(body, "SatWebReceiver: alerts test message.");
    }

    delivery
        .set_secret(Channel::Ntfy, Some(Sensitive::new(NTFY_TOKEN.to_owned())))
        .unwrap();
    bench.security.publish(SecurityEvent::Lockout {
        client: "203.0.113.9".into(),
    });
    until("the alert", || server.count() >= 2);
    {
        let requests = server.requests.lock().unwrap();
        let (_, headers, body) = &requests[1];
        assert_eq!(headers["authorization"], format!("Bearer {NTFY_TOKEN}"));
        assert_eq!(headers["x-title"], "SatWebReceiver: alert raised");
        assert_eq!(
            (headers["x-priority"].as_str(), headers["x-tags"].as_str()),
            ("4", "warning")
        );
        assert!(body.starts_with("Alert raised (warning)\nRule: "), "{body}");
        assert!(body.contains("203.0.113.9"));
    }
    until("the counters", || {
        delivery.status(Channel::Ntfy).delivered >= 1
    });
    let status = delivery.status(Channel::Ntfy);
    assert_eq!(
        (status.enabled, status.configured, status.secret_set),
        (true, true, Some(true))
    );
    assert_eq!(delivery.status(Channel::Telegram).delivered, 0);

    let snapshot = bench.configuration.snapshot();
    assert!(
        !snapshot
            .settings()
            .to_value()
            .unwrap()
            .to_string()
            .contains("CANARY")
    );
    assert!(!format!("{status:?}").contains("CANARY"));
    until("the log", || log_text().contains("alert delivered"));
    assert!(!log_text().contains("CANARY") && !log_text().contains(TOPIC));
    delivery.set_secret(Channel::Ntfy, None).unwrap();
    assert_eq!(delivery.status(Channel::Ntfy).secret_set, Some(false));
    bench.stop(service);
}

#[test]
fn a_refused_ntfy_token_is_reported_with_the_status_and_never_with_the_token() {
    logs();
    let server = NtfyServer::start("401 Unauthorized");
    let bench = Bench::new(ntfy(&[], &server.base));
    let service = bench.service(None);
    let delivery = service.delivery();
    delivery
        .set_secret(Channel::Ntfy, Some(Sensitive::new(NTFY_TOKEN.to_owned())))
        .unwrap();
    let outcome = delivery.test(Channel::Ntfy).unwrap();
    assert_eq!(outcome.error, Some(DeliveryError::Rejected(401)));
    assert_eq!(outcome.error.unwrap().code(), "rejected");
    assert_eq!(server.count(), 1);
    assert!(!format!("{:?}", delivery.status(Channel::Ntfy)).contains("CANARY"));
    assert!(!log_text().contains("CANARY"));

    // Without a private-network permission a server on this computer is refused.
    let mut alerts = ntfy(&[], &server.base);
    alerts.channels.ntfy.allow_private = false;
    let bench = Bench::new(alerts);
    let service = bench.service(None);
    let outcome = service.delivery().test(Channel::Ntfy).unwrap();
    assert_eq!(outcome.error, Some(DeliveryError::DestinationRefused));
    assert_eq!(server.count(), 1);
}

// ---- the e-mail channel (task 319) ---------------------------------------------------------------

const MAIL_PASSWORD: &str = "CANARY smtp-password-93";
const MAIL_USER: &str = "station-user";

/// How the stand-in SMTP server behaves.
#[derive(Clone, Copy)]
struct Smtp {
    /// TLS from the first byte.
    implicit: bool,
    /// Offers `STARTTLS`.
    starttls: bool,
    /// The mechanisms offered after `AUTH`.
    mechanisms: &'static str,
    /// The answer to the credentials.
    auth: &'static str,
    /// The answer to a recipient.
    recipient: &'static str,
    /// Sends a line in the clear right after the answer to `STARTTLS`.
    injects: bool,
}

const SUBMISSION: Smtp = Smtp {
    implicit: true,
    starttls: false,
    mechanisms: "PLAIN LOGIN",
    auth: "235 2.7.0 ok",
    recipient: "250 ok",
    injects: false,
};

/// What one connection said: the commands (`tls` or `clear` first) and the text after `DATA`.
#[derive(Default, Clone)]
struct Conversation {
    commands: Vec<String>,
    data: String,
}

struct SmtpServer {
    port: u16,
    certificate: rustls::pki_types::CertificateDer<'static>,
    conversations: Arc<Mutex<Vec<Conversation>>>,
}

trait Wire: Read + Write + Send {}
impl<T: Read + Write + Send> Wire for T {}

fn read_line(wire: &mut dyn Wire) -> Option<String> {
    let mut line = Vec::new();
    let mut byte = [0_u8; 1];
    while !line.ends_with(b"\r\n") {
        if wire.read(&mut byte).ok()? == 0 {
            return None;
        }
        line.push(byte[0]);
    }
    line.truncate(line.len() - 2);
    String::from_utf8(line).ok()
}

impl SmtpServer {
    fn start(behaviour: Smtp) -> Self {
        let rcgen::CertifiedKey { cert, signing_key } =
            rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_owned()]).unwrap();
        let certificate = cert.der().clone();
        let key = rustls::pki_types::PrivatePkcs8KeyDer::from(signing_key.serialize_der());
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certificate.clone()], key.into())
        .unwrap();
        let config = Arc::new(config);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let conversations: Arc<Mutex<Vec<Conversation>>> = Arc::default();
        let seen = Arc::clone(&conversations);
        std::thread::spawn(move || {
            while let Ok((stream, _)) = listener.accept() {
                let index = {
                    let mut all = seen.lock().unwrap();
                    all.push(Conversation::default());
                    all.len() - 1
                };
                let _ = Self::talk(stream, behaviour, &config, &seen, index);
            }
        });
        Self {
            port,
            certificate,
            conversations,
        }
    }

    fn talk(
        stream: std::net::TcpStream,
        behaviour: Smtp,
        config: &Arc<rustls::ServerConfig>,
        seen: &Mutex<Vec<Conversation>>,
        index: usize,
    ) -> Option<()> {
        let secure = |stream| {
            let server = rustls::ServerConnection::new(Arc::clone(config)).unwrap();
            Box::new(rustls::StreamOwned::new(server, stream))
        };
        let raw = stream.try_clone().ok()?;
        let mut tls = behaviour.implicit;
        let mut wire: Box<dyn Wire> = if tls {
            secure(stream)
        } else {
            Box::new(stream)
        };
        let say = |wire: &mut Box<dyn Wire>, text: &str| {
            wire.write_all(format!("{text}\r\n").as_bytes()).ok()?;
            wire.flush().ok()
        };
        say(&mut wire, "220 mail.example ready")?;
        loop {
            let line = read_line(&mut *wire)?;
            let mark = if tls { "tls" } else { "clear" };
            seen.lock().unwrap()[index]
                .commands
                .push(format!("{mark} {line}"));
            let verb = line.split(' ').next().unwrap_or_default().to_owned();
            match verb.as_str() {
                "EHLO" => {
                    let mut text = "250-mail.example\r\n250-SIZE 1000000".to_owned();
                    if behaviour.starttls && !tls {
                        text.push_str("\r\n250-STARTTLS");
                    }
                    if !behaviour.mechanisms.is_empty() {
                        text.push_str("\r\n250-AUTH ");
                        text.push_str(behaviour.mechanisms);
                    }
                    say(&mut wire, &format!("{text}\r\n250 HELP"))?;
                }
                "STARTTLS" if behaviour.injects => say(&mut wire, "220 go\r\n250 injected")?,
                "STARTTLS" => {
                    say(&mut wire, "220 go")?;
                    wire = secure(raw.try_clone().ok()?);
                    tls = true;
                }
                "AUTH" if line == "AUTH LOGIN" => {
                    for prompt in ["334 VXNlcm5hbWU6", "334 UGFzc3dvcmQ6"] {
                        say(&mut wire, prompt)?;
                        let answer = read_line(&mut *wire)?;
                        seen.lock().unwrap()[index]
                            .commands
                            .push(format!("{mark} {answer}"));
                    }
                    say(&mut wire, behaviour.auth)?;
                }
                "AUTH" => say(&mut wire, behaviour.auth)?,
                "RCPT" => say(&mut wire, behaviour.recipient)?,
                "DATA" => {
                    say(&mut wire, "354 go")?;
                    let mut data = String::new();
                    loop {
                        let line = read_line(&mut *wire)?;
                        if line == "." {
                            break;
                        }
                        data.push_str(&line);
                        data.push('\n');
                    }
                    seen.lock().unwrap()[index].data = data;
                    say(&mut wire, "250 queued")?;
                }
                "QUIT" => return say(&mut wire, "221 bye"),
                _ => say(&mut wire, "250 ok")?,
            }
        }
    }

    fn count(&self) -> usize {
        self.conversations.lock().unwrap().len()
    }

    fn conversation(&self, index: usize) -> Conversation {
        self.conversations.lock().unwrap()[index].clone()
    }
}

fn base64_of(text: &str) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(text)
}

/// The headers and the decoded text of a message.
fn mail_parts(data: &str) -> (String, String) {
    use base64::Engine;
    let (head, body) = data.split_once("\n\n").unwrap();
    assert!(body.lines().all(|line| line.len() <= 76));
    let text = base64::engine::general_purpose::STANDARD
        .decode(body.replace('\n', ""))
        .unwrap();
    (head.to_owned(), String::from_utf8(text).unwrap())
}

fn email(sources: &[AlertSource], port: u16, security: SmtpSecurity) -> Alerts {
    let mut alerts = rules(sources);
    let email = &mut alerts.channels.email;
    email.enabled = true;
    email.host = Some("127.0.0.1".to_owned());
    email.port = port;
    email.security = security;
    email.username = (security != SmtpSecurity::None).then(|| MAIL_USER.to_owned());
    email.from = Some("station@mail.example".to_owned());
    email.to = vec!["a@mail.example".to_owned(), "b@other.example".to_owned()];
    email.allow_private = true;
    alerts
}

/// One test message to a server that behaves like that.
fn mail_test(behaviour: Smtp, security: SmtpSecurity) -> (Option<DeliveryError>, SmtpServer) {
    logs();
    let server = SmtpServer::start(behaviour);
    let bench = Bench::new(email(&[], server.port, security));
    let service = bench.service(None);
    let delivery = service.delivery();
    delivery.trust_smtp_certificate(server.certificate.clone());
    delivery
        .set_secret(
            Channel::Email,
            Some(Sensitive::new(MAIL_PASSWORD.to_owned())),
        )
        .unwrap();
    let outcome = delivery.test(Channel::Email).unwrap();
    assert!(!format!("{:?}", delivery.status(Channel::Email)).contains("CANARY"));
    (outcome.error, server)
}

#[test]
fn an_email_test_and_a_real_alert_arrive_over_implicit_tls_and_the_password_is_nowhere_else() {
    logs();
    let server = SmtpServer::start(SUBMISSION);
    let bench = Bench::new(email(
        &[AlertSource::SecurityLockout],
        server.port,
        SmtpSecurity::Tls,
    ));
    let mut service = bench.service(None);
    let delivery = service.delivery();
    delivery.trust_smtp_certificate(server.certificate.clone());
    bench.start(&mut service);

    // A user name without a password sends nothing.
    let outcome = delivery.test(Channel::Email).unwrap();
    assert_eq!(outcome.error, Some(DeliveryError::NotConfigured));
    assert_eq!(server.count(), 0);
    delivery
        .set_secret(
            Channel::Email,
            Some(Sensitive::new(MAIL_PASSWORD.to_owned())),
        )
        .unwrap();
    let outcome = delivery.test(Channel::Email).unwrap();
    assert_eq!(
        (outcome.error, outcome.test, outcome.attempts),
        (None, true, 1)
    );
    let first = server.conversation(0);
    let credentials = base64_of(&format!("\0{MAIL_USER}\0{MAIL_PASSWORD}"));
    assert_eq!(
        first.commands[..6],
        [
            "tls EHLO [127.0.0.1]".to_owned(),
            format!("tls AUTH PLAIN {credentials}"),
            "tls MAIL FROM:<station@mail.example>".to_owned(),
            "tls RCPT TO:<a@mail.example>".to_owned(),
            "tls RCPT TO:<b@other.example>".to_owned(),
            "tls DATA".to_owned(),
        ]
    );
    let (head, text) = mail_parts(&first.data);
    assert!(head.contains("From: SatWebReceiver <station@mail.example>\nTo: a@mail.example,\n b@other.example\nSubject: SatWebReceiver: test\nDate: "), "{head}");
    assert_eq!(text, "SatWebReceiver: alerts test message.");

    bench.security.publish(SecurityEvent::Lockout {
        client: "203.0.113.9".into(),
    });
    until("the alert", || {
        server.count() >= 2 && !server.conversation(1).data.is_empty()
    });
    let (head, text) = mail_parts(&server.conversation(1).data);
    assert!(
        head.contains("Subject: SatWebReceiver: alert raised (security-lockout)\n"),
        "{head}"
    );
    assert!(
        head.contains("@mail.example>\nAuto-Submitted: auto-generated\n"),
        "{head}"
    );
    assert!(
        text.starts_with("Alert raised (warning)\r\nRule: security-lockout"),
        "{text}"
    );
    assert!(text.contains("203.0.113.9"));
    until("the counters", || {
        delivery.status(Channel::Email).delivered >= 1
    });

    let status = delivery.status(Channel::Email);
    assert_eq!(
        (status.enabled, status.configured, status.secret_set),
        (true, true, Some(true))
    );
    let snapshot = bench.configuration.snapshot();
    assert!(
        !snapshot
            .settings()
            .to_value()
            .unwrap()
            .to_string()
            .contains("CANARY")
    );
    until("the log", || log_text().contains("alert delivered"));
    let log = log_text();
    assert!(
        !log.contains("CANARY") && !log.contains(&credentials) && !log.contains("mail.example")
    );
    bench.stop(service);
}

#[test]
fn starttls_protects_the_password_and_nothing_goes_on_without_it() {
    let submission = Smtp {
        implicit: false,
        starttls: true,
        mechanisms: "LOGIN",
        ..SUBMISSION
    };
    let (error, server) = mail_test(submission, SmtpSecurity::StartTls);
    assert_eq!(error, None);
    let said = server.conversation(0);
    assert_eq!(
        said.commands[..3],
        [
            "clear EHLO [127.0.0.1]",
            "clear STARTTLS",
            "tls EHLO [127.0.0.1]"
        ]
    );
    assert_eq!(said.commands[3], "tls AUTH LOGIN");
    assert_eq!(said.commands[4], format!("tls {}", base64_of(MAIL_USER)));
    assert_eq!(
        said.commands[5],
        format!("tls {}", base64_of(MAIL_PASSWORD))
    );
    assert!(!said.data.is_empty());

    // A server (or someone on the way) that hides STARTTLS, or speaks before the TLS.
    for (behaviour, commands) in [
        (
            Smtp {
                starttls: false,
                ..submission
            },
            1,
        ),
        (
            Smtp {
                injects: true,
                ..submission
            },
            2,
        ),
    ] {
        let (error, server) = mail_test(behaviour, SmtpSecurity::StartTls);
        assert_eq!(error, Some(DeliveryError::TlsFailed));
        let said = server.conversation(0);
        assert_eq!(said.commands.len(), commands, "{:?}", said.commands);
    }
}

#[test]
fn a_refused_sign_in_recipient_or_certificate_is_reported_and_nothing_is_sent() {
    let refused = Smtp {
        auth: "535 5.7.8 CANARY bad credentials",
        ..SUBMISSION
    };
    let (error, server) = mail_test(refused, SmtpSecurity::Tls);
    assert_eq!(error, Some(DeliveryError::AuthenticationFailed(Some(535))));
    assert!(
        !server
            .conversation(0)
            .commands
            .iter()
            .any(|c| c.contains("MAIL"))
    );
    let (error, _) = mail_test(
        Smtp {
            mechanisms: "",
            ..SUBMISSION
        },
        SmtpSecurity::Tls,
    );
    assert_eq!(error, Some(DeliveryError::AuthenticationFailed(None)));
    let (error, server) = mail_test(
        Smtp {
            recipient: "550 no such user",
            ..SUBMISSION
        },
        SmtpSecurity::Tls,
    );
    assert_eq!(error, Some(DeliveryError::Rejected(550)));
    assert!(server.conversation(0).data.is_empty());
    assert!(!log_text().contains("CANARY"));

    // The certificate of the stand-in is not one of the accepted roots.
    let server = SmtpServer::start(SUBMISSION);
    let bench = Bench::new(email(&[], server.port, SmtpSecurity::Tls));
    let service = bench.service(None);
    let delivery = service.delivery();
    delivery
        .set_secret(
            Channel::Email,
            Some(Sensitive::new(MAIL_PASSWORD.to_owned())),
        )
        .unwrap();
    let outcome = delivery.test(Channel::Email).unwrap();
    assert_eq!(outcome.error, Some(DeliveryError::TlsFailed));
    assert!(server.conversation(0).commands.is_empty());
}

#[test]
fn an_email_without_protection_goes_only_inside_and_only_when_allowed() {
    let relay = Smtp {
        implicit: false,
        mechanisms: "",
        ..SUBMISSION
    };
    let (error, server) = mail_test(relay, SmtpSecurity::None);
    assert_eq!(error, None);
    assert!(
        !server
            .conversation(0)
            .commands
            .iter()
            .any(|c| c.contains("AUTH"))
    );

    for (host, allow_private) in [
        ("127.0.0.1", false),
        ("8.8.8.8", true),
        ("169.254.169.254", true),
    ] {
        let mut alerts = email(&[], server.port, SmtpSecurity::None);
        alerts.channels.email.host = Some(host.to_owned());
        alerts.channels.email.allow_private = allow_private;
        // Straight to the transport: the configuration refuses the first one already.
        let settings = &alerts.channels.email;
        let result = smtp::send(&smtp::Mail {
            host,
            port: settings.port,
            security: settings.security,
            sign_in: None,
            from: "a@b.example",
            to: &settings.to,
            message: &swr_alert::delivery::email_test_message(
                swr_config::InterfaceLanguage::English,
                SystemTime::now(),
            ),
            allow_private,
            extra_root: None,
            timeout: Duration::from_secs(5),
        });
        assert_eq!(result, Err(DeliveryError::DestinationRefused), "{host}");
    }
    assert_eq!(server.count(), 1);
}

#[test]
fn an_email_that_the_server_defers_is_tried_a_limited_number_of_times() {
    logs();
    let server = SmtpServer::start(Smtp {
        recipient: "451 try later",
        ..SUBMISSION
    });
    let bench = Bench::new(email(
        &[AlertSource::SecurityLockout],
        server.port,
        SmtpSecurity::Tls,
    ));
    let mut service = bench.service(None);
    let delivery = service.delivery();
    delivery.trust_smtp_certificate(server.certificate.clone());
    delivery
        .set_secret(
            Channel::Email,
            Some(Sensitive::new(MAIL_PASSWORD.to_owned())),
        )
        .unwrap();
    bench.start(&mut service);
    bench.security.publish(SecurityEvent::Lockout {
        client: "203.0.113.9".into(),
    });
    // Raised and resolved: two messages of three attempts each.
    until("the final failures", || {
        delivery.status(Channel::Email).failed == 2
    });
    let last = delivery.status(Channel::Email).last.unwrap();
    assert_eq!(
        (last.error, last.attempts),
        (Some(DeliveryError::ServerFailed(451)), 3)
    );
    assert_eq!(server.count(), 6);
    bench.stop(service);
}

#[test]
fn a_silent_smtp_server_ends_in_a_timeout() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let started = Instant::now();
    for security in [SmtpSecurity::Tls, SmtpSecurity::StartTls] {
        let result = smtp::send(&smtp::Mail {
            host: "127.0.0.1",
            port: listener.local_addr().unwrap().port(),
            security,
            sign_in: None,
            from: "a@b.example",
            to: &["c@d.example".to_owned()],
            message: &swr_alert::delivery::email_test_message(
                swr_config::InterfaceLanguage::English,
                SystemTime::now(),
            ),
            allow_private: true,
            extra_root: None,
            timeout: Duration::from_millis(400),
        });
        assert_eq!(result, Err(DeliveryError::Timeout));
    }
    assert!(started.elapsed() < Duration::from_secs(10));
}
