// SPDX-License-Identifier: GPL-3.0-or-later

//! Reception under alerts (task 322): the same simulated reception with an induced loss runs with
//! the alerts off and with every source enabled, a flood of events and a failing external channel;
//! the reception metrics (Sample Loss, Buffer Overruns, sample rate) stay within the same bounds,
//! the queues of the alerts stay bounded and the delivery slows down with the degradation level.
//! The device is the simulated driver; no hardware.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::cast_precision_loss
)]

#[allow(dead_code)]
#[path = "../src/alerts/mod.rs"]
mod alerts;
#[allow(dead_code)]
#[path = "../src/outbound.rs"]
mod outbound;
#[path = "../src/reception_metrics.rs"]
mod reception_metrics;
#[allow(dead_code)]
#[path = "../src/smtp.rs"]
mod smtp;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use alerts::{AlertService, Feeds, Modules};
use reception_metrics::{BUFFER_OVERRUNS, ReceptionSource, SAMPLE_LOSS, SAMPLE_RATE};
use swr_alert::delivery::{Channel, Retry};
use swr_alert::{AlertEvent, AlertRecord, RecordKind, Trigger};
use swr_api::AlertDelivery;
use swr_auth::{SecretStore, SecurityEvent};
use swr_config::{
    AlertCondition, AlertRule, AlertSeverity, AlertSource, Alerts, ConfigManager, Real, Settings,
};
use swr_core::{
    DegradationController, DegradationState, DegradationThresholds, EventBus, LoadSignal,
    SampleFormat, Service, ShutdownSignal, StandardState, ThreadManager,
};
use swr_device::{
    ConnectionManager, ConnectionSettings, ConsumerClass, DeviceId, DeviceManager,
    DiscoverySettings, DriverSource, SubscriberSpec,
};
use swr_dsp::recording::Recordings;
use swr_monitor::{MeasurementSource, Reading, Value};
use swr_sdr_hal::contract::{AgcSetting, DeviceSettings, GainMode, Hertz, SamplesPerSecond};
use swr_sdr_hal::simulated::{self, Pacing, Profile, SimulatedUnit};
use swr_storage::db::{Database, DatabaseOptions};

const INJECTED_LOSS: u64 = 4_000;
const WINDOW: Duration = Duration::from_secs(8);
const FLOOD: u64 = 20_000;

fn value(readings: &[Reading], name: &str) -> Option<f64> {
    readings
        .iter()
        .find(|r| r.name == name)
        .and_then(|r| r.value.as_ref())
        .and_then(Value::as_f64)
}

/// A stand-in endpoint on this computer that answers every request with `reply`.
struct Receiver {
    url: String,
    count: Arc<Mutex<usize>>,
}

impl Receiver {
    fn start(reply: &'static str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/load", listener.local_addr().unwrap());
        let count: Arc<Mutex<usize>> = Arc::default();
        let seen = Arc::clone(&count);
        std::thread::spawn(move || {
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
                *seen.lock().unwrap() += 1;
                let _ = write!(
                    stream,
                    "HTTP/1.1 {reply}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
            }
        });
        Self { url, count }
    }

    fn count(&self) -> usize {
        *self.count.lock().unwrap()
    }
}

/// Every source enabled, firing at once, and the webhook on `url`.
fn every_source(url: &str) -> Alerts {
    let mut alerts = Alerts::default();
    alerts.noise.repeat_interval_minutes = 0;
    alerts.noise.grouping_seconds = 0;
    alerts.rules = AlertSource::ALL
        .iter()
        .map(|source| {
            let condition = source.spec().conditions[0];
            let rule = AlertRule {
                source: *source,
                condition,
                threshold: (condition == AlertCondition::Absent).then_some(Real(0.035)),
                for_seconds: 0,
                severity: AlertSeverity::Warning,
                enabled: true,
            };
            (source.name().replace(['.', '_'], "-"), rule)
        })
        .collect();
    let webhook = &mut alerts.channels.webhook;
    webhook.enabled = true;
    webhook.url = Some(url.to_owned());
    webhook.allow_private = true;
    alerts
}

/// The alerts service over empty buses of its own, with its database and the runtime it needs.
struct Bench {
    runtime: tokio::runtime::Runtime,
    security: EventBus<SecurityEvent>,
    service: AlertService,
    shutdown: ShutdownSignal,
    _dir: tempfile::TempDir,
}

impl Bench {
    fn new(alerts: Alerts, connections: &ConnectionManager, load: DegradationState) -> Self {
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
        let configuration = Arc::new(ConfigManager::new(
            Settings {
                alerts,
                ..Settings::default()
            },
            EventBus::new(),
        ));
        let security = EventBus::new();
        let service = AlertService::new(
            Feeds::subscribe(Modules {
                configuration: &configuration,
                connections,
                transitions: &EventBus::new(),
                pipelines: Box::new(Vec::new),
                station: Box::new(|| StandardState::Running),
                storage: &EventBus::new(),
                removed: None,
                receptions: &EventBus::new(),
                security: Some(&security),
                backups: None,
                measurements: Box::new(Vec::new),
                load,
            }),
            database,
            SecretStore::new(credentials),
            Retry {
                waits: vec![Duration::from_millis(50); 2],
            },
            threads,
        );
        Self {
            runtime: tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_time()
                .build()
                .unwrap(),
            security,
            service,
            shutdown: ShutdownSignal::new(),
            _dir: dir,
        }
    }

    fn start(&mut self) {
        let _inside = self.runtime.enter();
        self.service.start(self.shutdown.clone()).unwrap();
    }

    fn counter(&self, name: &str) -> i64 {
        let readings = self.service.metrics().sample().unwrap();
        match readings.iter().find(|r| r.name == name).unwrap().value {
            Some(Value::Integer(value)) => i64::try_from(value).unwrap(),
            ref other => panic!("{other:?}"),
        }
    }

    fn stop(mut self) {
        self.shutdown.trigger();
        self.service.stop();
    }
}

struct Outcome {
    rate: f64,
    loss: f64,
    overruns: f64,
}

/// One reception of `WINDOW` with an induced loss and a consumer that keeps up; `during` runs
/// beside it (the flood of alerts, or nothing).
fn reception(
    name: &str,
    connections_out: &mut Option<ConnectionManager>,
    during: &dyn Fn(),
) -> Outcome {
    let installed = simulated::install(SimulatedUnit {
        pacing: Pacing::RealTime,
        ..SimulatedUnit::new(name, Profile::Minimal)
    })
    .unwrap();
    let id = DeviceId::parse(&format!("simulated:sn:SIM-{name}")).unwrap();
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
    let dir = std::env::temp_dir().join(format!("swr-load-{name}-{}", std::process::id()));
    let recordings = Recordings::new(
        dir.clone(),
        swr_dsp::recording::RecordingLimits::default(),
        Arc::new(|_: &str| unreachable!()),
        Arc::new(|_: &Path| None),
        ThreadManager::new(),
        "test".to_owned(),
    );
    let mut source = ReceptionSource::new(connections.clone(), recordings);
    connections.connect(&id).unwrap();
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
        .unwrap();
    let mut receiver = connections
        .subscribe(
            &id,
            &SubscriberSpec::new("pipeline", ConsumerClass::Processing, 64),
        )
        .unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let drain = {
        let stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let _ = receiver.pop_timeout(Duration::from_millis(50));
            }
        })
    };
    connections.start_stream(&id).unwrap();
    installed.faults().lose_samples(INJECTED_LOSS);
    let begin = Instant::now();
    during();
    let mut rates = Vec::new();
    let mut last = Vec::new();
    while begin.elapsed() < WINDOW {
        std::thread::sleep(Duration::from_millis(500));
        last = source.sample().unwrap_or_default();
        if begin.elapsed() > WINDOW / 2
            && let Some(rate) = value(&last, SAMPLE_RATE)
        {
            rates.push(rate);
        }
    }
    let outcome = Outcome {
        rate: rates.iter().sum::<f64>() / rates.len() as f64,
        loss: value(&last, SAMPLE_LOSS).unwrap(),
        overruns: value(&last, BUFFER_OVERRUNS).unwrap(),
    };
    stop.store(true, Ordering::Relaxed);
    drain.join().unwrap();
    connections.shutdown(Duration::from_secs(10));
    simulated::uninstall(installed.descriptor());
    let _ = std::fs::remove_dir_all(dir);
    *connections_out = Some(connections);
    outcome
}

#[test]
fn reception_is_unchanged_under_a_flood_of_alerts_and_a_failing_channel() {
    // Reference: the alerts do not run.
    let mut keep = None;
    let without = reception("loadoff", &mut keep, &|| {});
    assert!(without.loss >= INJECTED_LOSS as f64, "{}", without.loss);

    // The same with every source enabled, a flood and a channel that answers 503.
    let endpoint = Receiver::start("503 Service Unavailable");
    let devices = DeviceManager::new(
        DriverSource::registry(),
        DiscoverySettings::default(),
        EventBus::new(),
    );
    let idle = ConnectionManager::new(devices, ConnectionSettings::default(), None);
    let mut bench = Bench::new(
        every_source(&endpoint.url),
        &idle,
        DegradationState::default(),
    );
    bench.start();
    let security = bench.security.clone();
    let with = reception("loadon", &mut keep, &move || {
        let security = security.clone();
        std::thread::spawn(move || {
            for n in 0..FLOOD {
                let client = format!("203.0.113.{}", n % 250);
                security.publish(SecurityEvent::SignInFailed {
                    client: client.clone(),
                    user: Some(format!("user-{n}")),
                });
                if n % 100 == 0 {
                    security.publish(SecurityEvent::Lockout { client });
                }
            }
        });
    });

    // The reception metrics stay within the same bounds.
    assert_eq!(
        with.loss, without.loss,
        "loss {} vs {}",
        with.loss, without.loss
    );
    assert_eq!(
        with.overruns, without.overruns,
        "{} vs {}",
        with.overruns, without.overruns
    );
    assert_eq!(with.overruns, 0.0);
    assert!(
        (with.rate - without.rate).abs() <= 0.15 * without.rate,
        "rate {} vs {}",
        with.rate,
        without.rate
    );

    // The alerts did work, and their queues are bounded: what did not fit was counted.
    assert!(bench.counter("alerts.raised") > 0);
    let processed = bench.counter("alerts.raised") + bench.counter("alerts.suppressed");
    let lost = bench.counter("alerts.events_lost") + bench.counter("alerts.records_lost");
    println!(
        "load: rate {:.0}/{:.0}, loss {}, raised+suppressed {processed}, lost {lost}, deliveries failed {}, dropped {}, sent {}",
        without.rate,
        with.rate,
        with.loss,
        bench.counter("alerts.deliveries_failed"),
        bench.counter("alerts.deliveries_dropped"),
        endpoint.count()
    );
    // A channel that fails is retried a bounded number of times per message (three attempts) and
    // the queue of the channel holds 64 messages: no unbounded growth.
    let status = bench.service.delivery().status(Channel::Webhook);
    assert!(status.queued <= 64, "{}", status.queued);
    bench.stop();
}

/// A raised alert for the delivery queues.
fn raised(n: u64) -> AlertEvent {
    let now = SystemTime::now();
    AlertEvent {
        id: Arc::from(format!("load-{n}")),
        record: AlertRecord {
            alert: n,
            kind: RecordKind::Raised,
            rule: Arc::from("cpu"),
            source: AlertSource::SystemCpu,
            trigger: Trigger::Above(90.0),
            severity: AlertSeverity::Warning,
            subjects: vec![Arc::from("station")],
            subject_count: 1,
            value: Some(95.0),
            occurrences: 0,
            since: now,
            raised: now,
            resolved: None,
            at: now,
        },
    }
}

fn delivered_in(level: Option<u8>) -> usize {
    let endpoint = Receiver::start("200 OK");
    let mut controller = DegradationController::new(DegradationThresholds {
        elevated: 60,
        high: 75,
        critical: 90,
    });
    if let Some(load) = level {
        controller.update(LoadSignal {
            cpu_percent: Some(load),
            ..LoadSignal::default()
        });
    }
    let devices = DeviceManager::new(
        DriverSource::registry(),
        DiscoverySettings::default(),
        EventBus::new(),
    );
    let idle = ConnectionManager::new(devices, ConnectionSettings::default(), None);
    let mut alerts = every_source(&endpoint.url);
    alerts.rules.clear();
    let mut bench = Bench::new(alerts, &idle, controller.state());
    let bus = bench.service.events();
    bench.start();
    for n in 0..5 {
        bus.publish(raised(n));
    }
    std::thread::sleep(Duration::from_secs(3));
    let sent = endpoint.count();
    bench.stop();
    sent
}

#[test]
fn delivery_slows_down_with_the_degradation_level_like_operational_information() {
    let normal = delivered_in(None);
    let critical = delivered_in(Some(95));
    assert_eq!(normal, 5);
    assert!(critical <= 1, "{critical}");
}
