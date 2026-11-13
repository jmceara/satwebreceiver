// SPDX-License-Identifier: GPL-3.0-or-later

//! The Bias-T policy of the device manager against the simulated driver: default off, explicit
//! on and off, refusals, state and provenance, the stored choice after a reconnection, release
//! and shutdown, and the audit log (docs/modules/swr-device.md#bias-t-policy). No hardware; the
//! one test that needs a real unit is `tests/hw_bias_tee.rs`.

// Test helpers may unwrap and panic.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, Once};
use std::thread;
use std::time::{Duration, Instant};

use swr_config::{ConfigManager, SdrDevice, Settings};
use swr_core::{EventBus, SampleFormat, Subscription};
use swr_device::{
    AcquisitionSettings, BiasTeeCapability, BiasTeeReading, BiasTeeRefusal, BiasTeeStatus,
    ConfigDeviceStore, ConnectionError, ConnectionEvent, ConnectionManager, ConnectionSettings,
    DeviceId, DeviceManager, DeviceStore, DiscoverySettings, DriverSource, Lifecycle, ManualClock,
    Provenance, ReconnectPolicy,
};
use swr_sdr_hal::contract::{
    AgcSetting, BiasTeeOrigin, BiasTeeState, BiasTeeSupport, Capabilities, Decibels, Device,
    DeviceSettings, DeviceStatus, GainMode, Hertz, SamplesPerSecond, StreamReader,
};
use swr_sdr_hal::simulated::{self, InstalledUnit, Pacing, Profile, SimulatedUnit};
use swr_sdr_hal::{DeviceDescriptor, DriverId, SdrHalError};

/// A guard against a hang, not an expectation: a loaded machine may be slow.
const WAIT: Duration = Duration::from_secs(60);

// ---- log capture: the audit trail is asserted on what was logged --------------------------------

/// One log record: its level, its fields and its message.
#[derive(Clone, Debug)]
struct Record {
    level: tracing::Level,
    fields: HashMap<String, String>,
}

static RECORDS: Mutex<Vec<Record>> = Mutex::new(Vec::new());

#[derive(Default)]
struct Fields(HashMap<String, String>);

impl tracing::field::Visit for Fields {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn fmt::Debug) {
        self.0.insert(field.name().to_owned(), format!("{value:?}"));
    }

    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        self.0.insert(field.name().to_owned(), value.to_owned());
    }

    fn record_bool(&mut self, field: &tracing::field::Field, value: bool) {
        self.0.insert(field.name().to_owned(), value.to_string());
    }
}

struct Capture;

impl tracing::Subscriber for Capture {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        let mut fields = Fields::default();
        event.record(&mut fields);
        RECORDS.lock().unwrap().push(Record {
            level: *event.metadata().level(),
            fields: fields.0,
        });
    }

    fn enter(&self, _: &tracing::span::Id) {}

    fn exit(&self, _: &tracing::span::Id) {}
}

fn capture_logs() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        tracing::subscriber::set_global_default(Capture).unwrap();
    });
}

/// The Bias-T changes written to the log for a device, oldest first: origin and new state.
fn audit(id: &DeviceId) -> Vec<(String, bool)> {
    RECORDS
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.fields.get("device").map(String::as_str) == Some(id.as_str()))
        .filter(|r| r.fields.get("category").map(String::as_str) == Some("SDR"))
        .filter(|r| {
            r.fields
                .get("message")
                .is_some_and(|m| m.starts_with("Bias-T switched"))
        })
        .map(|r| (r.fields["origin"].clone(), r.fields["enabled"] == "true"))
        .collect()
}

/// The audit records of a device whose message starts with `prefix`.
fn records(id: &DeviceId, prefix: &str) -> Vec<Record> {
    RECORDS
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.fields.get("device").map(String::as_str) == Some(id.as_str()))
        .filter(|r| {
            r.fields
                .get("message")
                .is_some_and(|m| m.starts_with(prefix))
        })
        .cloned()
        .collect()
}

// ---- rig --------------------------------------------------------------------------------------

struct Rig {
    manager: ConnectionManager,
    clock: ManualClock,
    events: Subscription<ConnectionEvent>,
}

fn settings() -> ConnectionSettings {
    ConnectionSettings {
        max_connected: 2,
        command_timeout: Duration::from_secs(5),
        open_timeout: Duration::from_secs(5),
        poll_interval: Duration::from_millis(2),
        acquisition: AcquisitionSettings {
            block_samples: 4096,
            read_timeout: Duration::from_millis(5),
            ..AcquisitionSettings::default()
        },
        reconnect: ReconnectPolicy {
            enabled: true,
            initial_interval: Duration::from_secs(1),
            max_interval: Duration::from_secs(4),
        },
        ..ConnectionSettings::default()
    }
}

fn rig(sources: Vec<DriverSource>, store: Option<Arc<dyn DeviceStore>>) -> Rig {
    let devices = DeviceManager::new(
        sources,
        DiscoverySettings {
            simulated_devices_enabled: true,
            ..DiscoverySettings::default()
        },
        EventBus::new(),
    );
    let clock = ManualClock::new();
    let manager =
        ConnectionManager::with_clock(devices.clone(), settings(), store, Arc::new(clock.clone()));
    let events = manager.events().subscribe(4096);
    devices.scan_now();
    Rig {
        manager,
        clock,
        events,
    }
}

/// A configuration document with its store.
fn store() -> (Arc<ConfigManager>, Arc<dyn DeviceStore>) {
    let config = Arc::new(ConfigManager::new(Settings::default(), EventBus::new()));
    let store: Arc<dyn DeviceStore> = Arc::new(ConfigDeviceStore::new(Arc::clone(&config)));
    (config, store)
}

fn edit_entry(config: &ConfigManager, id: &DeviceId, change: impl FnOnce(&mut SdrDevice)) {
    let snapshot = config.snapshot();
    let mut document = snapshot.settings().clone();
    change(
        document
            .sdr
            .devices
            .entry(id.as_str().to_owned())
            .or_default(),
    );
    config.apply(snapshot.revision(), document).unwrap();
}

fn stored_choice(config: &ConfigManager, id: &DeviceId) -> Option<bool> {
    config
        .snapshot()
        .settings()
        .sdr
        .devices
        .get(id.as_str())
        .map(|entry| entry.bias_tee)
}

/// A simulated unit on the bench and its identifier.
fn unit(name: &str, profile: Profile) -> (InstalledUnit, DeviceId) {
    let installed = simulated::install(SimulatedUnit {
        pacing: Pacing::RealTime,
        ..SimulatedUnit::new(name, profile)
    })
    .unwrap();
    let id = DeviceId::parse(&format!("simulated:sn:SIM-{name}")).unwrap();
    (installed, id)
}

/// Settings of the full profile (it has a Bias-T with read-back).
fn full(bias_tee: bool) -> DeviceSettings {
    DeviceSettings {
        frequency: Hertz(137_100_000),
        sample_rate: SamplesPerSecond(2_400_000),
        bandwidth: None,
        gain: GainMode::Overall(Decibels(20.0)),
        agc: AgcSetting::Off,
        bias_tee,
        format: SampleFormat::Cu8,
        device_settings: Vec::new(),
    }
}

impl Rig {
    fn wait_for(&self, what: &str, want: impl Fn(&ConnectionEvent) -> bool) -> ConnectionEvent {
        let deadline = Instant::now() + WAIT;
        while Instant::now() < deadline {
            match self.events.try_recv() {
                Some(delivery) if want(&delivery.event) => return delivery.event,
                Some(_) => {}
                None => thread::sleep(Duration::from_millis(1)),
            }
        }
        panic!("timed out waiting for {what}");
    }

    fn wait_state(&self, id: &DeviceId, lifecycle: Lifecycle) {
        self.wait_for(&format!("{id} {lifecycle}"), |e| {
            matches!(e, ConnectionEvent::StateChanged { id: i, current, .. }
                if i == id && current.lifecycle == lifecycle)
        });
    }

    /// The device is lost (unplugged): the status probe notices, the device goes to
    /// `Reconnecting`.
    fn lose(&self, installed: &InstalledUnit, id: &DeviceId) {
        installed.faults().disconnect();
        self.clock.advance(Duration::from_secs(1));
        self.wait_state(id, Lifecycle::Reconnecting);
    }

    /// The unit is plugged in again and the clock runs until the reconnection succeeds.
    fn reconnect(&self, installed: &InstalledUnit, id: &DeviceId) {
        installed.faults().clear();
        let deadline = Instant::now() + WAIT;
        while Instant::now() < deadline {
            self.clock.advance(Duration::from_secs(1));
            let until = Instant::now() + Duration::from_millis(50);
            while Instant::now() < until {
                match self.events.try_recv() {
                    Some(delivery)
                        if matches!(&delivery.event,
                            ConnectionEvent::ReconnectAttempt { id: i, failure: None, .. }
                                if i == id) =>
                    {
                        return;
                    }
                    Some(_) => {}
                    None => thread::sleep(Duration::from_millis(1)),
                }
            }
        }
        panic!("timed out waiting for the reconnection of {id}");
    }

    fn bias(&self, id: &DeviceId) -> BiasTeeStatus {
        self.manager.bias_tee(id).unwrap()
    }
}

fn wait_until(what: &str, condition: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !condition() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(2));
    }
}

fn read_back(enabled: bool) -> BiasTeeReading {
    BiasTeeReading::Known {
        enabled,
        provenance: Provenance::ReadBack,
    }
}

// ---- default off --------------------------------------------------------------------------------

#[test]
fn a_device_is_off_after_connecting_and_its_bias_tee_is_known_before_and_after() {
    capture_logs();
    let (installed, id) = unit("bias-default", Profile::Full);
    let (config, store) = store();
    let rig = rig(DriverSource::registry(), Some(store));

    // Listed but not open: nothing is known of its Bias-T; an unknown device has no answer.
    assert_eq!(rig.bias(&id), BiasTeeStatus::unknown(false));
    assert_eq!(
        rig.manager
            .bias_tee(&DeviceId::parse("simulated:sn:SIM-nobody").unwrap()),
        None
    );

    rig.manager.connect(&id).unwrap();
    assert!(!installed.faults().bias_tee_output());
    let status = rig.bias(&id);
    let BiasTeeCapability::Supported(limits) = &status.capability else {
        panic!("{status:?}");
    };
    assert!(limits.readback);
    assert_eq!(limits.limitations, ["Simulated: no power is delivered."]);
    assert_eq!(status.reading, read_back(false));
    assert!(!status.choice);
    // Nothing was written: the choice is off because the operator never made one.
    assert_eq!(stored_choice(&config, &id), None);
    rig.manager.shutdown(WAIT);
    simulated::uninstall(installed.descriptor());
}

#[test]
fn a_unit_left_powered_is_switched_off_when_it_connects_unless_the_operator_chose_otherwise() {
    capture_logs();
    let (installed, id) = unit("bias-left-on", Profile::Full);
    let (config, store) = store();
    let rig = rig(DriverSource::registry(), Some(store));
    rig.manager.connect(&id).unwrap();
    rig.manager.configure(&id, &full(false)).unwrap();
    rig.manager.set_bias_tee(&id, true).unwrap();
    assert!(installed.faults().bias_tee_output());

    // The unit is unplugged while powered: nothing can switch it off, like a real unit.
    rig.lose(&installed, &id);
    assert!(installed.faults().bias_tee_output());
    rig.manager.disconnect(&id).unwrap();
    // The operator edits the configuration to off (the stored choice was on).
    edit_entry(&config, &id, |entry| entry.bias_tee = false);
    installed.faults().clear();

    // Connecting applies the stored settings with the Bias-T off, then the choice, off.
    rig.manager.connect(&id).unwrap();
    assert!(!installed.faults().bias_tee_output());
    assert_eq!(rig.bias(&id).reading, read_back(false));
    rig.manager.disconnect(&id).unwrap();

    // A value the operator set to on is applied on connect, with the origin in the log.
    edit_entry(&config, &id, |entry| entry.bias_tee = true);
    rig.manager.connect(&id).unwrap();
    assert!(installed.faults().bias_tee_output());
    assert_eq!(rig.bias(&id).reading, read_back(true));
    assert!(rig.bias(&id).choice);
    let log = audit(&id);
    assert_eq!(
        log.last_chunk::<2>().unwrap(),
        &[
            ("configuration".to_owned(), false),
            ("configuration".to_owned(), true)
        ]
    );
    rig.manager.shutdown(WAIT);
    simulated::uninstall(installed.descriptor());
}

// ---- explicit on and off ------------------------------------------------------------------------

#[test]
fn the_operator_switches_the_bias_tee_on_and_off_and_the_choice_is_stored() {
    capture_logs();
    let (installed, id) = unit("bias-explicit", Profile::Full);
    let (config, store) = store();
    let rig = rig(DriverSource::registry(), Some(store));
    let snapshots = rig.manager.snapshots().subscribe(64);
    rig.manager.connect(&id).unwrap();
    rig.manager.configure(&id, &full(false)).unwrap();

    assert!(rig.manager.set_bias_tee(&id, true).unwrap());
    assert!(installed.faults().bias_tee_output());
    assert_eq!(rig.bias(&id).reading, read_back(true));
    assert!(rig.bias(&id).choice);
    assert_eq!(stored_choice(&config, &id), Some(true));
    // The status of the manager says it too.
    assert_eq!(
        rig.manager.status(&id).unwrap().bias_tee.reading,
        read_back(true)
    );
    rig.clock.advance(Duration::from_secs(1));
    wait_until("a snapshot with the Bias-T on", || {
        while let Some(delivery) = snapshots.try_recv() {
            if delivery.event.bias_tee.reading == read_back(true) {
                return true;
            }
        }
        false
    });

    assert!(!rig.manager.set_bias_tee(&id, false).unwrap());
    assert!(!installed.faults().bias_tee_output());
    assert_eq!(rig.bias(&id).reading, read_back(false));
    assert!(!rig.bias(&id).choice);
    assert_eq!(stored_choice(&config, &id), Some(false));

    // A complete configuration carries the Bias-T too: the operator's decision.
    rig.manager.configure(&id, &full(true)).unwrap();
    assert!(installed.faults().bias_tee_output());
    assert_eq!(stored_choice(&config, &id), Some(true));
    // One that keeps it as it is changes nothing and is not logged as a change.
    let changes = audit(&id).len();
    rig.manager.configure(&id, &full(true)).unwrap();
    assert_eq!(audit(&id).len(), changes);
    rig.manager.configure(&id, &full(false)).unwrap();
    assert!(!installed.faults().bias_tee_output());
    assert_eq!(stored_choice(&config, &id), Some(false));

    // It may change while streaming on a unit that accepts it.
    rig.manager.start_stream(&id).unwrap();
    assert!(rig.manager.set_bias_tee(&id, true).unwrap());
    assert!(installed.faults().bias_tee_output());
    rig.manager.shutdown(WAIT);
    simulated::uninstall(installed.descriptor());
}

// ---- refusals -----------------------------------------------------------------------------------

#[test]
fn incompatible_commands_are_refused_with_their_reason_and_change_nothing() {
    capture_logs();
    let (plain, plain_id) = unit("bias-plain", Profile::Minimal);
    let (lost, lost_id) = unit("bias-refused-lost", Profile::Full);
    let (config, store) = store();
    let rig = rig(DriverSource::registry(), Some(store));

    // Not connected.
    assert_eq!(
        rig.manager.set_bias_tee(&plain_id, true),
        Err(ConnectionError::BiasTee(BiasTeeRefusal::NotConnected))
    );

    // A unit without a Bias-T: on and off are refused; so is a configuration that asks for it.
    rig.manager.connect(&plain_id).unwrap();
    let status = rig.bias(&plain_id);
    assert_eq!(status.capability, BiasTeeCapability::Unsupported);
    assert_eq!(status.reading, BiasTeeReading::Absent);
    for enabled in [true, false] {
        assert_eq!(
            rig.manager.set_bias_tee(&plain_id, enabled),
            Err(ConnectionError::BiasTee(BiasTeeRefusal::Unsupported))
        );
    }
    let mut asks = settings_for_minimal();
    asks.bias_tee = true;
    assert_eq!(
        rig.manager.configure(&plain_id, &asks),
        Err(ConnectionError::BiasTee(BiasTeeRefusal::Unsupported))
    );
    // A configuration that does not ask for it is fine on that unit.
    rig.manager
        .configure(&plain_id, &settings_for_minimal())
        .unwrap();
    let error = rig.manager.set_bias_tee(&plain_id, true).unwrap_err();
    assert_eq!(error.code(), "device.bias_tee_unsupported");
    assert!(error.to_string().contains("no Bias-T"));
    assert_eq!(stored_choice(&config, &plain_id), Some(false));

    // A device being reconnected: its capability is unknown, nothing is commanded blindly.
    rig.manager.connect(&lost_id).unwrap();
    rig.manager.configure(&lost_id, &full(false)).unwrap();
    rig.lose(&lost, &lost_id);
    assert_eq!(rig.bias(&lost_id), BiasTeeStatus::unknown(false));
    assert_eq!(
        rig.manager.set_bias_tee(&lost_id, true),
        Err(ConnectionError::BiasTee(BiasTeeRefusal::Unknown))
    );
    assert_eq!(stored_choice(&config, &lost_id), Some(false));
    assert!(!lost.faults().bias_tee_output());

    // Every refusal is in the audit trail, with its origin and its code.
    for (id, code) in [
        (&plain_id, "device.bias_tee_unsupported"),
        (&plain_id, "device.bias_tee_not_connected"),
        (&lost_id, "device.bias_tee_unknown"),
    ] {
        let refused = records(id, "Bias-T command refused");
        assert!(
            refused.iter().any(|r| r.fields["code"] == code
                && r.fields["origin"] == "operator"
                && r.level == tracing::Level::WARN),
            "{code}"
        );
    }
    assert_eq!(audit(&plain_id), Vec::<(String, bool)>::new());
    rig.manager.shutdown(WAIT);
    simulated::uninstall(plain.descriptor());
    simulated::uninstall(lost.descriptor());
}

fn settings_for_minimal() -> DeviceSettings {
    DeviceSettings {
        frequency: Hertz(137_100_000),
        sample_rate: SamplesPerSecond(250_000),
        bandwidth: None,
        gain: GainMode::Stages(vec![swr_sdr_hal::contract::StageGain {
            stage: "tuner".to_owned(),
            level: swr_sdr_hal::contract::GainLevel::Decibels(Decibels(20.0)),
        }]),
        agc: AgcSetting::Off,
        bias_tee: false,
        format: SampleFormat::Cu8,
        device_settings: Vec::new(),
    }
}

// ---- state and provenance -----------------------------------------------------------------------

/// A device whose driver cannot read the Bias-T back: it declares so and reports the last
/// commanded state, whatever the unit under it says.
struct Commanded {
    inner: Box<dyn Device>,
    capabilities: Capabilities,
}

impl Commanded {
    fn new(inner: Box<dyn Device>) -> Self {
        let capabilities = Self::without_readback(inner.capabilities());
        Self {
            inner,
            capabilities,
        }
    }

    fn without_readback(capabilities: &Capabilities) -> Capabilities {
        let mut capabilities = capabilities.clone();
        if let BiasTeeSupport::Supported { readback, .. } = &mut capabilities.bias_tee {
            *readback = false;
        }
        capabilities
    }

    fn follow<T>(&mut self, result: Result<T, SdrHalError>) -> Result<T, SdrHalError> {
        self.capabilities = Self::without_readback(self.inner.capabilities());
        result
    }
}

impl Device for Commanded {
    fn descriptor(&self) -> &DeviceDescriptor {
        self.inner.descriptor()
    }

    fn disconnect(&mut self) -> Result<(), SdrHalError> {
        self.inner.disconnect()
    }

    fn configure(&mut self, settings: &DeviceSettings) -> Result<DeviceSettings, SdrHalError> {
        let result = self.inner.configure(settings);
        self.follow(result)
    }

    fn set_frequency(&mut self, frequency: Hertz) -> Result<Hertz, SdrHalError> {
        self.inner.set_frequency(frequency)
    }

    fn set_sample_rate(&mut self, rate: SamplesPerSecond) -> Result<SamplesPerSecond, SdrHalError> {
        let result = self.inner.set_sample_rate(rate);
        self.follow(result)
    }

    fn set_bandwidth(&mut self, bandwidth: Option<Hertz>) -> Result<Option<Hertz>, SdrHalError> {
        self.inner.set_bandwidth(bandwidth)
    }

    fn set_gain(&mut self, gain: &GainMode) -> Result<GainMode, SdrHalError> {
        self.inner.set_gain(gain)
    }

    fn set_agc(&mut self, agc: &AgcSetting) -> Result<AgcSetting, SdrHalError> {
        self.inner.set_agc(agc)
    }

    fn set_bias_tee(&mut self, enabled: bool) -> Result<bool, SdrHalError> {
        self.inner.set_bias_tee(enabled)
    }

    fn start_stream(&mut self) -> Result<Box<dyn StreamReader>, SdrHalError> {
        self.inner.start_stream()
    }

    fn stop_stream(&mut self) -> Result<(), SdrHalError> {
        self.inner.stop_stream()
    }

    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    fn status(&self) -> DeviceStatus {
        let mut status = self.inner.status();
        // Even a driver that claims a read-back it cannot make is reported as commanded.
        status.bias_tee = status.bias_tee.map(|state| BiasTeeState {
            origin: BiasTeeOrigin::ReadBack,
            ..state
        });
        status
    }
}

#[test]
fn a_state_the_driver_cannot_read_back_is_reported_as_commanded_never_as_read_back() {
    capture_logs();
    let (installed, _) = unit("bias-commanded-unit", Profile::Full);
    let target = installed.descriptor().clone();
    let descriptor = DeviceDescriptor {
        driver: DriverId::RtlSdr,
        manufacturer: "Maker".to_owned(),
        model: "No read-back".to_owned(),
        serial: Some("NR1".to_owned()),
        path: "rtlsdr:nr1".to_owned(),
        simulated: false,
    };
    let listed = descriptor.clone();
    let source = DriverSource::stub(DriverId::RtlSdr, true, false, move || {
        Ok(vec![listed.clone()])
    })
    .with_connect(move |_| {
        let device: Box<dyn Device> =
            Box::new(Commanded::new(simulated::entry_point().connect(&target)?));
        Ok(device)
    });
    let (config, store) = store();
    let rig = rig(vec![source], Some(store));
    let id = DeviceId::parse("rtlsdr:sn:NR1").unwrap();
    rig.manager.connect(&id).unwrap();
    rig.manager.configure(&id, &full(false)).unwrap();

    let commanded = |enabled| BiasTeeReading::Known {
        enabled,
        provenance: Provenance::Commanded,
    };
    let status = rig.bias(&id);
    let BiasTeeCapability::Supported(limits) = &status.capability else {
        panic!("{status:?}");
    };
    assert!(!limits.readback);
    assert_eq!(status.reading, commanded(false));
    rig.manager.set_bias_tee(&id, true).unwrap();
    assert_eq!(rig.bias(&id).reading, commanded(true));
    assert_eq!(
        rig.manager.status(&id).unwrap().bias_tee.reading,
        commanded(true)
    );
    assert_eq!(stored_choice(&config, &id), Some(true));
    assert!(
        records(&id, "Bias-T switched on")
            .iter()
            .all(|r| r.fields["provenance"] == "commanded")
    );
    rig.manager.shutdown(WAIT);
    simulated::uninstall(installed.descriptor());
}

// ---- reconnection -------------------------------------------------------------------------------

#[test]
fn after_an_unexpected_loss_the_state_is_unknown_and_the_stored_choice_is_applied_again() {
    capture_logs();
    let (installed, id) = unit("bias-reconnect", Profile::Full);
    let (config, store) = store();
    let rig = rig(DriverSource::registry(), Some(store));
    rig.manager.connect(&id).unwrap();
    rig.manager.configure(&id, &full(false)).unwrap();
    rig.manager.set_bias_tee(&id, true).unwrap();
    rig.manager.start_stream(&id).unwrap();

    rig.lose(&installed, &id);
    // Unknown, not "on": the unit cannot be reached. The choice is remembered.
    let status = rig.bias(&id);
    assert_eq!(status.capability, BiasTeeCapability::Unknown);
    assert_eq!(status.reading, BiasTeeReading::Unknown);
    assert!(status.choice);
    let snapshot = rig.manager.status(&id).unwrap();
    assert_eq!(snapshot.bias_tee.reading, BiasTeeReading::Unknown);
    assert_eq!(stored_choice(&config, &id), Some(true));

    rig.reconnect(&installed, &id);
    rig.wait_state(&id, Lifecycle::Streaming);
    assert!(installed.faults().bias_tee_output());
    assert_eq!(rig.bias(&id).reading, read_back(true));
    assert_eq!(
        audit(&id),
        [
            ("operator".to_owned(), true),
            ("reconnect".to_owned(), true)
        ]
    );
    rig.manager.shutdown(WAIT);
    simulated::uninstall(installed.descriptor());
}

#[test]
fn the_bias_tee_state_is_current_when_the_reconnection_is_announced() {
    // A reader that acts on the first sign of the reconnection (the attempt, or the state change
    // to connected) must find the read-back state of the reconnected unit, never the unknown
    // state of the lost one: the status is refreshed before either is published. A reader as fast
    // as the worker, on a saturated machine, is what used to see `Unknown` here.
    capture_logs();
    let (installed, id) = unit("bias-announce", Profile::Full);
    let (_config, store) = store();
    let rig = rig(DriverSource::registry(), Some(store));
    rig.manager.connect(&id).unwrap();
    rig.manager.configure(&id, &full(false)).unwrap();
    rig.manager.set_bias_tee(&id, true).unwrap();
    rig.manager.start_stream(&id).unwrap();
    rig.lose(&installed, &id);
    assert_eq!(rig.bias(&id).reading, BiasTeeReading::Unknown);

    installed.faults().clear();
    let deadline = Instant::now() + WAIT;
    let mut announced = false;
    while !announced {
        assert!(Instant::now() < deadline, "the reconnection never happened");
        rig.clock.advance(Duration::from_secs(1));
        let until = Instant::now() + Duration::from_millis(20);
        while Instant::now() < until && !announced {
            match rig.events.try_recv() {
                Some(delivery) => {
                    announced = match &delivery.event {
                        ConnectionEvent::ReconnectAttempt {
                            id: i,
                            failure: None,
                            ..
                        } => i == &id,
                        ConnectionEvent::StateChanged { id: i, current, .. } => {
                            i == &id
                                && matches!(
                                    current.lifecycle,
                                    Lifecycle::Connected | Lifecycle::Streaming
                                )
                        }
                        _ => false,
                    };
                    if announced {
                        // Read at once, in the thread that received the announcement.
                        assert_eq!(rig.bias(&id).reading, read_back(true));
                    }
                }
                None => thread::sleep(Duration::from_millis(1)),
            }
        }
    }
    rig.manager.shutdown(WAIT);
    simulated::uninstall(installed.descriptor());
}

#[test]
fn a_device_lost_without_reconnection_reports_an_unknown_state() {
    capture_logs();
    let (installed, id) = unit("bias-lost", Profile::Full);
    let (config, store) = store();
    edit_entry(&config, &id, |entry| entry.reconnect.enabled = false);
    let rig = rig(DriverSource::registry(), Some(store));
    rig.manager.connect(&id).unwrap();
    rig.manager.configure(&id, &full(true)).unwrap();
    installed.faults().disconnect();
    rig.clock.advance(Duration::from_secs(1));
    rig.wait_state(&id, Lifecycle::Lost);
    assert_eq!(rig.bias(&id), BiasTeeStatus::unknown(true));
    rig.manager.shutdown(WAIT);
    simulated::uninstall(installed.descriptor());
}

// ---- release and shutdown -----------------------------------------------------------------------

#[test]
fn the_bias_tee_is_switched_off_on_release_and_on_shutdown_but_the_choice_is_kept() {
    capture_logs();
    let (installed, id) = unit("bias-release", Profile::Full);
    let (config, store) = store();
    let rig = rig(DriverSource::registry(), Some(store));
    rig.manager.connect(&id).unwrap();
    rig.manager.configure(&id, &full(false)).unwrap();
    rig.manager.set_bias_tee(&id, true).unwrap();
    assert!(installed.faults().bias_tee_output());

    // Orderly release.
    rig.manager.disconnect(&id).unwrap();
    assert!(!installed.faults().bias_tee_output());
    assert_eq!(
        stored_choice(&config, &id),
        Some(true),
        "the choice is the operator's"
    );
    assert_eq!(rig.bias(&id), BiasTeeStatus::unknown(true));

    // Connecting again applies the choice; the shutdown switches it off, a stream included.
    rig.manager.connect(&id).unwrap();
    assert!(installed.faults().bias_tee_output());
    rig.manager.start_stream(&id).unwrap();
    rig.manager.shutdown(WAIT);
    assert!(!installed.faults().bias_tee_output());
    assert_eq!(
        audit(&id),
        [
            ("operator".to_owned(), true),
            ("shutdown".to_owned(), false),
            ("configuration".to_owned(), true),
            ("shutdown".to_owned(), false)
        ]
    );
    assert_eq!(stored_choice(&config, &id), Some(true));
    simulated::uninstall(installed.descriptor());
}

#[test]
fn every_change_is_logged_in_the_sdr_category_with_its_origin_and_provenance() {
    capture_logs();
    let (installed, id) = unit("bias-audit", Profile::Full);
    let (_, store) = store();
    let rig = rig(DriverSource::registry(), Some(store));
    rig.manager.connect(&id).unwrap();
    rig.manager.configure(&id, &full(false)).unwrap();
    rig.manager.set_bias_tee(&id, true).unwrap();
    rig.manager.set_bias_tee(&id, false).unwrap();
    rig.manager.shutdown(WAIT);

    let switched = records(&id, "Bias-T switched");
    assert_eq!(switched.len(), 2, "{switched:?}");
    for record in &switched {
        assert_eq!(record.fields["category"], "SDR");
        assert_eq!(record.fields["origin"], "operator");
        assert_eq!(record.fields["provenance"], "read_back");
        assert_eq!(record.level, tracing::Level::INFO);
    }
    assert_eq!(
        audit(&id),
        [
            ("operator".to_owned(), true),
            ("operator".to_owned(), false)
        ]
    );
    simulated::uninstall(installed.descriptor());
}
