// SPDX-License-Identifier: GPL-3.0-or-later

//! Remote sources under connection management (task 280, ADR-034): listing without a connection,
//! network failures at Connect, at start-up and while streaming becoming `Reconnecting`, the
//! source's policy, the identity check, the shared connection limit and the change check of the
//! configuration facade.
//!
//! The protocol drivers are tasks 281 and 282: a minimal stub protocol stands in for them, over
//! the real transport of task 279 against its loopback test server. The stub reads a 5-byte
//! greeting (`STB1` and a model number), then serves the samples of the simulated unit
//! `SIM-<source>-<model>` while the connection lives: closing, stopping or stalling the server
//! ends the stream as a remote receiver would. Every reconnection wait is driven by a
//! `ManualClock`; only the network itself runs in real time, on loopback.

// Test helpers may unwrap and panic.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use swr_config::{Sdr, SdrRemoteSource};
use swr_core::{
    Cu8, EventBus, IqBlock, OverflowPolicy, Receiver, Service, ShutdownSignal, StandardState,
    StateReason, Subscription,
};
use swr_device::{
    AcquisitionSettings, ConnectionError, ConnectionEvent, ConnectionManager, ConnectionService,
    ConnectionSettings, ConsumerClass, DeviceId, DeviceManager, DeviceStore, DiscoverySettings,
    DriverSource, IDENTITY_CHANGED_CODE, IDENTITY_INCOMPATIBLE_CODE, LeaseError, Lifecycle,
    ManualClock, ReconnectPolicy, RemoteIdentity, RemoteSource, StaticRemoteSources, StoredDevice,
    SubscriberSpec,
};
use swr_sdr_hal::contract::{
    AgcSetting, Capabilities, ConnectionState, Decibels, Device, DeviceDescriptor, DeviceSettings,
    DeviceStatus, GainLevel, GainMode, Hertz, ReadInfo, RemoteEndpoint, SampleBuffer, SampleFormat,
    SamplesPerSecond, StageGain, StreamError, StreamReader,
};
use swr_sdr_hal::simulated::{self, InstalledUnit, Pacing, Profile, SimulatedUnit};
use swr_sdr_hal::testing::net::{Connection, Endpoint, NetLoss, Resolver, StreamSink, connect};
use swr_sdr_hal::testing::net_server::{ServerScript, TestServer};
use swr_sdr_hal::{DriverId, SdrHalError};

/// A guard against a hang, not an expectation.
const WAIT: Duration = Duration::from_secs(60);
/// The driver the stub protocol stands in for: none of the registry's drivers opens remote
/// sources before tasks 281 and 282, so a driver id is borrowed for the stub.
const STUB: DriverId = DriverId::Airspy;
/// A driver listed as not compiled, for a source this build cannot open.
const NOT_COMPILED: DriverId = DriverId::SoapySdr;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---- the stub protocol ---------------------------------------------------------------------

fn greeting(model: u8) -> Vec<u8> {
    let mut bytes = b"STB1".to_vec();
    bytes.push(model);
    bytes
}

fn script(model: u8) -> ServerScript {
    ServerScript {
        greeting: greeting(model),
        rate: Some(100_000),
        chunk_bytes: 1024,
        ..ServerScript::default()
    }
}

/// Drains the server's bytes: only the connection's life matters to the stub.
struct Discard;

impl StreamSink for Discard {
    fn on_bytes(&mut self, _: &[u8], _: Instant) -> Result<(), NetLoss> {
        Ok(())
    }

    fn on_end(&mut self, _: Option<NetLoss>) {}
}

type SharedConnection = Arc<Mutex<Connection>>;

fn loss_of(connection: &SharedConnection) -> Option<NetLoss> {
    lock(connection).loss()
}

/// Connect of the stub protocol.
fn stub_connect(endpoint: &RemoteEndpoint) -> Result<Box<dyn Device>, SdrHalError> {
    let mut link = connect(&Endpoint::from_remote(endpoint), &Resolver::SYSTEM)?;
    let mut hello = [0_u8; 5];
    match link.read_exact(&mut hello, endpoint.connect_timeout) {
        Ok(()) => {}
        Err(loss @ (NetLoss::Protocol | NetLoss::ProtocolVersion)) => return Err(loss.error()),
        // No greeting: a server busy with another client (ADR-034 decision 4).
        Err(_) => return Err(SdrHalError::DeviceBusy),
    }
    if &hello[..4] != b"STB1" {
        return Err(SdrHalError::ProtocolError);
    }
    let model = hello[4];
    let serial = format!("SIM-{}-{model}", endpoint.source_id);
    let unit = simulated::entry_point()
        .discover()?
        .into_iter()
        .find(|d| d.serial.as_deref() == Some(serial.as_str()))
        .ok_or(SdrHalError::DeviceNotFound)?;
    let inner = simulated::entry_point().connect(&unit)?;
    let connection = Arc::new(Mutex::new(link.start(Discard, 1024)?));
    Ok(Box::new(StubDevice {
        descriptor: DeviceDescriptor {
            driver: STUB,
            manufacturer: "Stub".to_owned(),
            model: format!("M{model}"),
            serial: None,
            path: endpoint.address(),
            simulated: false,
        },
        inner,
        connection,
    }))
}

/// A device of the stub protocol: the simulated unit's controls and samples, alive while the
/// connection lives.
struct StubDevice {
    descriptor: DeviceDescriptor,
    inner: Box<dyn Device>,
    connection: SharedConnection,
}

impl StubDevice {
    fn check(&self) -> Result<(), SdrHalError> {
        loss_of(&self.connection).map_or(Ok(()), |loss| Err(loss.error()))
    }
}

impl Device for StubDevice {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn disconnect(&mut self) -> Result<(), SdrHalError> {
        lock(&self.connection).close();
        self.inner.disconnect()
    }

    fn configure(&mut self, settings: &DeviceSettings) -> Result<DeviceSettings, SdrHalError> {
        self.check()?;
        self.inner.configure(settings)
    }

    fn set_frequency(&mut self, frequency: Hertz) -> Result<Hertz, SdrHalError> {
        self.check()?;
        self.inner.set_frequency(frequency)
    }

    fn set_sample_rate(&mut self, rate: SamplesPerSecond) -> Result<SamplesPerSecond, SdrHalError> {
        self.check()?;
        self.inner.set_sample_rate(rate)
    }

    fn set_bandwidth(&mut self, bandwidth: Option<Hertz>) -> Result<Option<Hertz>, SdrHalError> {
        self.check()?;
        self.inner.set_bandwidth(bandwidth)
    }

    fn set_gain(&mut self, gain: &GainMode) -> Result<GainMode, SdrHalError> {
        self.check()?;
        self.inner.set_gain(gain)
    }

    fn set_agc(&mut self, agc: &AgcSetting) -> Result<AgcSetting, SdrHalError> {
        self.check()?;
        self.inner.set_agc(agc)
    }

    fn set_bias_tee(&mut self, enabled: bool) -> Result<bool, SdrHalError> {
        self.check()?;
        self.inner.set_bias_tee(enabled)
    }

    fn start_stream(&mut self) -> Result<Box<dyn StreamReader>, SdrHalError> {
        self.check()?;
        Ok(Box::new(StubReader {
            inner: self.inner.start_stream()?,
            connection: Arc::clone(&self.connection),
        }))
    }

    fn stop_stream(&mut self) -> Result<(), SdrHalError> {
        self.inner.stop_stream()
    }

    fn capabilities(&self) -> &Capabilities {
        self.inner.capabilities()
    }

    fn capabilities_for(&self, settings: &DeviceSettings) -> std::borrow::Cow<'_, Capabilities> {
        self.inner.capabilities_for(settings)
    }

    fn status(&self) -> DeviceStatus {
        let mut status = self.inner.status();
        if let Some(loss) = loss_of(&self.connection) {
            status.connection = ConnectionState::Lost;
            status.last_error = Some(loss.error());
        }
        status
    }
}

struct StubReader {
    inner: Box<dyn StreamReader>,
    connection: SharedConnection,
}

impl StreamReader for StubReader {
    fn format(&self) -> SampleFormat {
        self.inner.format()
    }

    fn read(
        &mut self,
        buffer: SampleBuffer<'_>,
        timeout: Duration,
    ) -> Result<ReadInfo, StreamError> {
        if loss_of(&self.connection).is_some() {
            return Err(StreamError::Disconnected);
        }
        self.inner.read(buffer, timeout)
    }
}

// ---- the rig -------------------------------------------------------------------------------

/// A device store in memory.
#[derive(Debug, Default)]
struct MemoryStore {
    settings: Mutex<HashMap<DeviceId, DeviceSettings>>,
    identities: Mutex<HashMap<DeviceId, RemoteIdentity>>,
    startup: Vec<DeviceId>,
}

impl DeviceStore for MemoryStore {
    fn device(&self, id: &DeviceId) -> Option<StoredDevice> {
        Some(StoredDevice {
            connect_at_startup: self.startup.contains(id),
            reconnect: ReconnectPolicy::default(),
            settings: lock(&self.settings).get(id).cloned(),
            bias_tee: false,
        })
    }

    fn startup_devices(&self) -> Vec<DeviceId> {
        self.startup.clone()
    }

    fn save_settings(&self, id: &DeviceId, settings: &DeviceSettings) {
        lock(&self.settings).insert(id.clone(), settings.clone());
    }

    fn save_bias_tee(&self, _: &DeviceId, _: bool) {}

    fn remote_identity(&self, id: &DeviceId) -> Option<RemoteIdentity> {
        lock(&self.identities).get(id).cloned()
    }

    fn save_remote_identity(&self, id: &DeviceId, identity: &RemoteIdentity) {
        lock(&self.identities).insert(id.clone(), identity.clone());
    }
}

struct Rig {
    manager: ConnectionManager,
    clock: ManualClock,
    events: Subscription<ConnectionEvent>,
    sources: Arc<StaticRemoteSources>,
    store: Arc<MemoryStore>,
}

fn source(name: &str, port: u16) -> RemoteSource {
    let mut source = RemoteSource::new(name, STUB, "127.0.0.1", port);
    source.endpoint.connect_timeout = Duration::from_secs(2);
    source.endpoint.inactivity_timeout = Duration::from_millis(400);
    source.policy = ReconnectPolicy {
        enabled: true,
        initial_interval: Duration::from_secs(1),
        max_interval: Duration::from_secs(4),
    };
    source
}

fn rig(max_connected: usize, sources: Vec<RemoteSource>, store: MemoryStore) -> Rig {
    let mut drivers: Vec<DriverSource> = DriverSource::registry()
        .into_iter()
        .filter(|d| d.id() != STUB && d.id() != NOT_COMPILED)
        .collect();
    drivers.push(DriverSource::stub_remote(STUB, stub_connect));
    drivers.push(DriverSource::without_entry_point(
        NOT_COMPILED,
        StandardState::Unsupported,
    ));
    let devices = DeviceManager::new(
        drivers,
        DiscoverySettings {
            simulated_devices_enabled: true,
            ..DiscoverySettings::default()
        },
        EventBus::new(),
    );
    let provider = Arc::new(StaticRemoteSources::new(sources));
    devices.set_remote_sources(Arc::clone(&provider) as _);
    let clock = ManualClock::new();
    let store = Arc::new(store);
    let manager = ConnectionManager::with_clock(
        devices.clone(),
        ConnectionSettings {
            max_connected,
            command_timeout: Duration::from_secs(5),
            open_timeout: Duration::from_secs(5),
            poll_interval: Duration::from_millis(2),
            acquisition: AcquisitionSettings {
                block_samples: 4096,
                read_timeout: Duration::from_millis(5),
                ..AcquisitionSettings::default()
            },
            ..ConnectionSettings::default()
        },
        Some(Arc::clone(&store) as Arc<dyn DeviceStore>),
        Arc::new(clock.clone()),
    );
    let events = manager.events().subscribe(4096);
    devices.scan_now();
    Rig {
        manager,
        clock,
        events,
        sources: provider,
        store,
    }
}

/// The simulated unit a server of `source` serves as `model`.
fn unit(source: &str, model: u8, profile: Profile) -> InstalledUnit {
    simulated::install(SimulatedUnit {
        pacing: Pacing::RealTime,
        ..SimulatedUnit::new(&format!("{source}-{model}"), profile)
    })
    .unwrap()
}

/// A port where nothing listens (a host switched off), and its address to start a server on it.
fn port_off() -> (TestServer, SocketAddr) {
    let mut server = TestServer::start(script(1)).unwrap();
    server.stop();
    let address = server.addr();
    (server, address)
}

fn id_of(name: &str) -> DeviceId {
    DeviceId::remote(STUB, name)
}

impl Rig {
    fn wait_for(
        &self,
        what: &str,
        want: impl Fn(&ConnectionEvent) -> bool,
    ) -> (ConnectionEvent, Vec<ConnectionEvent>) {
        let deadline = Instant::now() + WAIT;
        let mut before = Vec::new();
        while Instant::now() < deadline {
            match self.events.try_recv() {
                Some(delivery) => {
                    if want(&delivery.event) {
                        return (delivery.event, before);
                    }
                    before.push(delivery.event);
                }
                None => thread::sleep(Duration::from_millis(1)),
            }
        }
        panic!("timed out waiting for {what}; got {before:?}");
    }

    fn wait_state(&self, id: &DeviceId, lifecycle: Lifecycle) -> Option<StateReason> {
        let (event, _) = self.wait_for(&format!("{id} {lifecycle}"), |e| {
            matches!(e, ConnectionEvent::StateChanged { id: i, current, .. }
                if i == id && current.lifecycle == lifecycle)
        });
        match event {
            ConnectionEvent::StateChanged { current, .. } => current.reason,
            _ => unreachable!(),
        }
    }

    /// Advances the clock by `by` and waits for the attempt it makes due.
    fn attempt(&self, id: &DeviceId, by: Duration) -> (u32, Option<String>, Option<Duration>) {
        self.clock.advance(by);
        match self
            .wait_for(
                "a reconnection attempt",
                |e| matches!(e, ConnectionEvent::ReconnectAttempt { id: i, .. } if i == id),
            )
            .0
        {
            ConnectionEvent::ReconnectAttempt {
                attempt,
                failure,
                next_in,
                ..
            } => (attempt, failure.map(|r| r.code().to_owned()), next_in),
            _ => unreachable!(),
        }
    }

    fn lifecycle(&self, id: &DeviceId) -> Lifecycle {
        self.manager.state(id).unwrap().lifecycle
    }

    fn drain(&self) -> Vec<ConnectionEvent> {
        let mut events = Vec::new();
        while let Some(delivery) = self.events.try_recv() {
            events.push(delivery.event);
        }
        events
    }
}

/// Whether `code` says that nothing answers at the address: a closed loopback port refuses at
/// once on Linux and after the connection retries on Windows, which can exceed the timeout.
fn unreachable(code: &str) -> bool {
    matches!(code, "sdr.connection_refused" | "sdr.connection_timeout")
}

/// Settings of the minimal simulated profile.
fn minimal() -> DeviceSettings {
    DeviceSettings {
        frequency: Hertz(137_100_000),
        gain: GainMode::Stages(vec![StageGain {
            stage: "tuner".to_owned(),
            level: GainLevel::Decibels(Decibels(20.0)),
        }]),
        ..full_only()
    }
}

fn read_ok(lease: &mut swr_device::StreamLease) -> ReadInfo {
    let mut block = vec![Cu8::default(); 1024];
    let deadline = Instant::now() + WAIT;
    loop {
        assert!(Instant::now() < deadline, "no samples");
        match lease.read(
            SampleBuffer::from(&mut block[..]),
            Duration::from_millis(50),
        ) {
            Ok(info) => return info,
            Err(LeaseError::Timeout | LeaseError::Interrupted(_)) => {}
            Err(other) => panic!("{other:?}"),
        }
    }
}

fn next_block(rx: &mut Receiver<IqBlock>) -> IqBlock {
    rx.pop_timeout(WAIT).unwrap().item
}

/// Settings the full simulated profile accepts and the minimal one refuses (2 GHz).
fn full_only() -> DeviceSettings {
    DeviceSettings {
        frequency: Hertz(2_000_000_000),
        sample_rate: SamplesPerSecond(250_000),
        bandwidth: None,
        gain: GainMode::Overall(Decibels(10.0)),
        agc: AgcSetting::Off,
        bias_tee: false,
        format: SampleFormat::Cu8,
        device_settings: Vec::new(),
    }
}

// ---- listing ---------------------------------------------------------------------------------

#[test]
fn every_configured_source_is_listed_without_opening_a_connection() {
    let server = TestServer::start(script(1)).unwrap();
    let mut offline = source("offline", 1);
    offline.policy.enabled = false;
    let mut unbuilt = RemoteSource::new("unbuilt", NOT_COMPILED, "127.0.0.1", 9);
    unbuilt.name = "Not in this build".to_owned();
    let rig = rig(
        4,
        vec![source("lst", server.port()), offline, unbuilt],
        MemoryStore::default(),
    );
    let list = rig.manager.devices().list();
    let entry = list.device(&id_of("lst")).expect("listed");
    let listing = entry.remote.as_ref().unwrap();
    assert_eq!(listing.driver_state, StandardState::Available);
    assert_eq!(listing.unreachable, None, "Available before any attempt");
    assert_eq!(entry.descriptor.path, server.addr().to_string());
    assert!(entry.stable_identifier);
    assert_eq!(rig.lifecycle(&id_of("lst")), Lifecycle::Detected);
    let unbuilt_id = DeviceId::remote(NOT_COMPILED, "unbuilt");
    let not_compiled = list.device(&unbuilt_id).expect("listed too");
    assert_eq!(
        not_compiled.remote.as_ref().unwrap().driver_state,
        StandardState::Unsupported
    );
    // Scans never connect.
    rig.manager.devices().scan_now();
    thread::sleep(Duration::from_millis(50));
    assert_eq!(server.accepted(), 0);
    assert_eq!(
        DeviceId::parse("airspy:net:lst"),
        Some(id_of("lst")),
        "the identifier reads back"
    );

    // A source whose driver is not compiled is refused with the driver's code, for good.
    assert_eq!(
        rig.manager.connect(&unbuilt_id),
        Err(ConnectionError::Driver(SdrHalError::DriverNotCompiled))
    );
    assert_eq!(rig.lifecycle(&unbuilt_id), Lifecycle::Failed);

    // Reconnection off: a network failure at Connect is final, and the list says why.
    let offline_id = id_of("offline");
    match rig.manager.connect(&offline_id) {
        Err(ConnectionError::Driver(error)) => assert!(unreachable(error.code()), "{error:?}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(rig.lifecycle(&offline_id), Lifecycle::Failed);
    rig.manager.devices().scan_now();
    let list = rig.manager.devices().list();
    let reason = list
        .device(&offline_id)
        .unwrap()
        .remote
        .as_ref()
        .unwrap()
        .unreachable
        .clone();
    assert!(unreachable(reason.unwrap().code()));

    // A source removed from a configuration nobody owns leaves the list at the next scan.
    rig.sources.set(vec![source("lst", server.port())]);
    rig.manager.devices().scan_now();
    assert!(rig.manager.devices().list().device(&offline_id).is_none());
    rig.manager.shutdown(WAIT);
}

// ---- unattended reconnection ------------------------------------------------------------------

#[test]
fn a_host_off_at_startup_is_connected_when_it_answers_without_a_command() {
    let installed = unit("boot", 1, Profile::Minimal);
    let (mut server, _) = port_off();
    let id = id_of("boot");
    let rig = rig(
        1,
        vec![source("boot", server.port())],
        MemoryStore {
            startup: vec![id.clone()],
            ..MemoryStore::default()
        },
    );
    let mut service = ConnectionService::new(rig.manager.clone());
    service.start(ShutdownSignal::new()).unwrap();
    let reason = rig.wait_state(&id, Lifecycle::Reconnecting).unwrap();
    assert!(unreachable(reason.code()), "{reason:?}");
    assert_eq!(
        rig.manager.connected(),
        std::slice::from_ref(&id),
        "a reconnecting source keeps its slot"
    );
    let (attempt, failure, next) = rig.attempt(&id, Duration::from_secs(1));
    assert_eq!(attempt, 1);
    assert!(unreachable(&failure.unwrap()));
    assert_eq!(next, Some(Duration::from_secs(2)));

    // The host comes back: the next attempt connects, nobody asks.
    server.restart().unwrap();
    assert_eq!(rig.attempt(&id, Duration::from_secs(2)), (2, None, None));
    assert_eq!(rig.lifecycle(&id), Lifecycle::Connected);
    let list = rig.manager.devices();
    list.scan_now();
    assert_eq!(
        list.list()
            .device(&id)
            .unwrap()
            .remote
            .as_ref()
            .unwrap()
            .unreachable,
        None
    );
    service.stop();
    simulated::uninstall(installed.descriptor());
}

#[test]
fn a_connect_to_a_host_that_is_off_reconnects_and_reports_why() {
    let installed = unit("op", 1, Profile::Minimal);
    let (mut server, _) = port_off();
    let id = id_of("op");
    let rig = rig(1, vec![source("op", server.port())], MemoryStore::default());
    match rig.manager.connect(&id) {
        Err(ConnectionError::ReconnectingAfter(reason)) => {
            assert!(unreachable(reason.code()), "{reason:?}");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(rig.lifecycle(&id), Lifecycle::Reconnecting);
    assert_eq!(
        rig.manager.configure(&id, &full_only()),
        Err(ConnectionError::Reconnecting)
    );
    server.restart().unwrap();
    assert_eq!(rig.attempt(&id, Duration::from_secs(1)), (1, None, None));
    assert_eq!(rig.lifecycle(&id), Lifecycle::Connected);
    rig.manager.shutdown(WAIT);
    simulated::uninstall(installed.descriptor());
}

#[test]
fn a_probe_of_a_remote_source_never_reconnects_and_reads_the_server_identity() {
    let installed = unit("pr", 1, Profile::Minimal);
    let (mut server, _) = port_off();
    let id = id_of("pr");
    let rig = rig(1, vec![source("pr", server.port())], MemoryStore::default());
    // A host that is off: the probe fails with the cause and leaves nothing owned.
    match rig.manager.probe_capabilities(&id) {
        Err(ConnectionError::Driver(error)) => assert!(unreachable(error.code()), "{error:?}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(rig.lifecycle(&id), Lifecycle::Failed);
    assert_eq!(rig.manager.next_attempt_in(&id), None);
    assert_eq!(rig.manager.connected(), Vec::<DeviceId>::new());
    // The server is back: the probe reads what it serves, then releases the slot.
    server.restart().unwrap();
    let probed = rig.manager.probe_capabilities(&id).unwrap();
    let identity = probed.identity.unwrap();
    assert_eq!(
        (identity.manufacturer.as_str(), identity.model.as_str()),
        ("Stub", "M1")
    );
    assert_eq!(rig.manager.connected(), Vec::<DeviceId>::new());
    rig.manager.shutdown(WAIT);
    simulated::uninstall(installed.descriptor());
}

#[test]
fn the_time_to_the_next_attempt_follows_the_backoff() {
    let installed = unit("nx", 1, Profile::Minimal);
    let (server, _) = port_off();
    let id = id_of("nx");
    let rig = rig(1, vec![source("nx", server.port())], MemoryStore::default());
    assert_eq!(rig.manager.next_attempt_in(&id), None);
    assert!(rig.manager.connect(&id).is_err());
    assert_eq!(
        rig.manager.next_attempt_in(&id),
        Some(Duration::from_secs(1))
    );
    rig.clock.advance(Duration::from_millis(400));
    assert_eq!(
        rig.manager.next_attempt_in(&id),
        Some(Duration::from_millis(600))
    );
    let (attempt, failure, next) = rig.attempt(&id, Duration::from_millis(600));
    assert_eq!(attempt, 1);
    assert!(unreachable(&failure.unwrap()));
    assert_eq!(next, Some(Duration::from_secs(2)));
    assert_eq!(
        rig.manager.next_attempt_in(&id),
        Some(Duration::from_secs(2))
    );
    rig.manager.disconnect(&id).unwrap();
    assert_eq!(rig.manager.next_attempt_in(&id), None);
    rig.manager.shutdown(WAIT);
    simulated::uninstall(installed.descriptor());
}

#[test]
fn a_server_stopped_while_streaming_returns_on_the_same_lease_and_subscription() {
    let installed = unit("loss", 1, Profile::Minimal);
    let mut server = TestServer::start(script(1)).unwrap();
    let id = id_of("loss");
    let rig = rig(
        1,
        vec![source("loss", server.port())],
        MemoryStore::default(),
    );
    rig.manager.connect(&id).unwrap();
    rig.manager.configure(&id, &minimal()).unwrap();
    // The consumer an instance attaches: it stays across the reconnection.
    let mut rx = rig
        .manager
        .subscribe(
            &id,
            &SubscriberSpec::new("pipeline", ConsumerClass::Processing, 256)
                .with_policy(OverflowPolicy::DropOldest),
        )
        .unwrap();
    rig.manager.start_stream(&id).unwrap();
    let _ = next_block(&mut rx);
    rig.drain();

    server.stop();
    let reason = rig.wait_state(&id, Lifecycle::Reconnecting).unwrap();
    assert_eq!(reason.code(), "sdr.device_disconnected");
    let (_, failure, _) = rig.attempt(&id, Duration::from_secs(1));
    assert!(unreachable(&failure.unwrap()));
    let listed = |rig: &Rig| {
        rig.manager.devices().scan_now();
        rig.manager
            .devices()
            .list()
            .device(&id)
            .unwrap()
            .remote
            .clone()
            .unwrap()
            .unreachable
    };
    assert!(listed(&rig).is_some_and(|r| unreachable(r.code())));

    server.restart().unwrap();
    let (attempt, failure, _) = rig.attempt(&id, Duration::from_secs(2));
    assert_eq!((attempt, failure), (2, None));
    rig.wait_state(&id, Lifecycle::Streaming);
    // The list no longer shows the failure of the earlier attempt while the source streams.
    assert_eq!(listed(&rig), None);
    // The same subscription receives again, after a discontinuity.
    let deadline = Instant::now() + WAIT;
    loop {
        assert!(Instant::now() < deadline, "no discontinuity seen");
        if next_block(&mut rx).metadata().discontinuity {
            break;
        }
    }
    assert!(rig.manager.status(&id).unwrap().stream.interruptions >= 1);
    rig.manager.shutdown(WAIT);
    simulated::uninstall(installed.descriptor());
}

#[test]
fn a_leased_stream_resumes_after_silence_and_a_busy_server_is_retried() {
    let installed = unit("quiet", 1, Profile::Minimal);
    let mut server = TestServer::start(script(1)).unwrap();
    let address = server.addr();
    let id = id_of("quiet");
    let rig = rig(
        1,
        vec![source("quiet", server.port())],
        MemoryStore::default(),
    );
    rig.manager.connect(&id).unwrap();
    rig.manager.configure(&id, &minimal()).unwrap();
    let mut lease = rig.manager.lease_stream(&id).unwrap();
    assert!(!read_ok(&mut lease).discontinuity);

    // Silence without a close: lost within the inactivity timeout (400 ms here).
    let stalled = Instant::now();
    server.stall();
    // The holder reads on: it is told of the interruption.
    let mut block = vec![Cu8::default(); 1024];
    loop {
        match lease.read(
            SampleBuffer::from(&mut block[..]),
            Duration::from_millis(50),
        ) {
            Ok(_) | Err(LeaseError::Timeout) => {}
            Err(LeaseError::Interrupted(_)) => break,
            Err(other) => panic!("{other:?}"),
        }
        assert!(stalled.elapsed() < WAIT, "the silence was not noticed");
    }
    let reason = rig.wait_state(&id, Lifecycle::Reconnecting).unwrap();
    assert_eq!(reason.code(), "sdr.stream_silent");
    assert!(stalled.elapsed() < Duration::from_secs(10));

    // The server is now busy with another client: it accepts and closes. Retried.
    server.stop();
    let mut busy = TestServer::start_at(
        address,
        ServerScript {
            close_on_accept: true,
            ..script(1)
        },
    )
    .unwrap();
    let (_, failure, next) = rig.attempt(&id, Duration::from_secs(1));
    assert_eq!(failure.as_deref(), Some("sdr.device_busy"));
    assert_eq!(next, Some(Duration::from_secs(2)));
    // The policy of an owned source applies at once.
    let mut faster = source("quiet", address.port());
    faster.policy.max_interval = Duration::from_secs(1);
    rig.sources.set(vec![faster]);
    let (_, failure, next) = rig.attempt(&id, Duration::from_secs(2));
    assert_eq!(failure.as_deref(), Some("sdr.device_busy"));
    assert_eq!(next, Some(Duration::from_secs(1)));

    busy.stop();
    let _server = TestServer::start_at(address, script(1)).unwrap();
    assert_eq!(rig.attempt(&id, Duration::from_secs(1)).1, None);
    let resumed = read_ok(&mut lease);
    assert!(resumed.discontinuity);
    assert_eq!(lease.resumptions(), 1);
    drop(lease);
    rig.manager.shutdown(WAIT);
    simulated::uninstall(installed.descriptor());
}

#[test]
fn a_disconnect_cancels_and_without_reconnection_a_loss_is_lost() {
    let installed = unit("cancel", 1, Profile::Minimal);
    let installed_off = unit("nopolicy", 1, Profile::Minimal);
    let (server, _) = port_off();
    let live = TestServer::start(script(1)).unwrap();
    let mut live = live;
    let mut nopolicy = source("nopolicy", live.port());
    nopolicy.policy.enabled = false;
    let rig = rig(
        2,
        vec![source("cancel", server.port()), nopolicy],
        MemoryStore::default(),
    );

    let id = id_of("cancel");
    assert!(matches!(
        rig.manager.connect(&id),
        Err(ConnectionError::ReconnectingAfter(_))
    ));
    rig.manager.disconnect(&id).unwrap();
    assert_eq!(rig.lifecycle(&id), Lifecycle::Detected);
    rig.drain();
    rig.clock.advance(Duration::from_secs(120));
    thread::sleep(Duration::from_millis(50));
    assert!(
        !rig.drain()
            .iter()
            .any(|e| matches!(e, ConnectionEvent::ReconnectAttempt { .. }))
    );

    let id = id_of("nopolicy");
    rig.manager.connect(&id).unwrap();
    rig.manager.configure(&id, &minimal()).unwrap();
    rig.manager.start_stream(&id).unwrap();
    live.stop();
    let reason = rig.wait_state(&id, Lifecycle::Lost).unwrap();
    assert_eq!(reason.code(), "sdr.device_disconnected");
    rig.manager.shutdown(WAIT);
    simulated::uninstall(installed.descriptor());
    simulated::uninstall(installed_off.descriptor());
}

#[test]
fn another_protocol_on_the_port_is_final() {
    let mut server = TestServer::start(ServerScript {
        greeting: b"RTL0abcd".to_vec(),
        ..script(1)
    })
    .unwrap();
    let id = id_of("wrong");
    let rig = rig(
        1,
        vec![source("wrong", server.port())],
        MemoryStore::default(),
    );
    assert_eq!(
        rig.manager.connect(&id),
        Err(ConnectionError::Driver(SdrHalError::ProtocolError))
    );
    assert_eq!(rig.lifecycle(&id), Lifecycle::Failed);
    assert_eq!(rig.manager.connected(), Vec::<DeviceId>::new());
    server.stop();
    rig.manager.shutdown(WAIT);
}

// ---- identity ----------------------------------------------------------------------------------

#[test]
fn a_changed_receiver_is_accepted_when_compatible_and_retried_when_not() {
    let units = [
        unit("ident", 1, Profile::Full),
        unit("ident", 2, Profile::Full),
        unit("ident", 3, Profile::Minimal),
    ];
    let mut server = TestServer::start(script(1)).unwrap();
    let address = server.addr();
    let id = id_of("ident");
    let rig = rig(
        1,
        vec![source("ident", server.port())],
        MemoryStore::default(),
    );

    // First connection: the identity is recorded.
    rig.manager.connect(&id).unwrap();
    let first = lock(&rig.store.identities).get(&id).cloned().unwrap();
    assert_eq!(first.model, "M1");
    rig.manager.configure(&id, &full_only()).unwrap();
    rig.manager.start_stream(&id).unwrap();

    // The server comes back with another receiver of the same kind: accepted, with a warning.
    server.stop();
    rig.wait_state(&id, Lifecycle::Reconnecting);
    let mut server = TestServer::start_at(address, script(2)).unwrap();
    rig.clock.advance(Duration::from_secs(1));
    let (changed, _) = rig.wait_for("the identity change", |e| {
        matches!(e, ConnectionEvent::IdentityChanged { .. })
    });
    let ConnectionEvent::IdentityChanged {
        previous, current, ..
    } = changed
    else {
        unreachable!()
    };
    assert_eq!(
        (previous.model.as_str(), current.model.as_str()),
        ("M1", "M2")
    );
    let reason = rig.wait_state(&id, Lifecycle::Streaming).unwrap();
    assert_eq!(reason.code(), IDENTITY_CHANGED_CODE);
    assert!(matches!(
        rig.manager.state(&id).unwrap().standard(),
        StandardState::Warning(_)
    ));
    assert_eq!(lock(&rig.store.identities)[&id].model, "M2");

    // A receiver that refuses the stored settings, met by a reconnection: refused, retried.
    server.stop();
    rig.wait_state(&id, Lifecycle::Reconnecting);
    let mut server = TestServer::start_at(address, script(3)).unwrap();
    let (_, failure, next) = rig.attempt(&id, Duration::from_secs(1));
    assert_eq!(failure.as_deref(), Some(IDENTITY_INCOMPATIBLE_CODE));
    assert!(next.is_some());
    assert_eq!(rig.lifecycle(&id), Lifecycle::Reconnecting);
    assert_eq!(
        lock(&rig.store.identities)[&id].model,
        "M2",
        "the stored identity is kept"
    );

    // The right receiver returns.
    server.stop();
    let mut server = TestServer::start_at(address, script(2)).unwrap();
    assert_eq!(rig.attempt(&id, Duration::from_secs(2)).1, None);
    rig.wait_state(&id, Lifecycle::Streaming);

    // The operator's own Connect accepts the other receiver with its defaults, with the warning.
    rig.manager.disconnect(&id).unwrap();
    server.stop();
    let _server = TestServer::start_at(address, script(3)).unwrap();
    rig.manager.connect(&id).unwrap();
    let state = rig.manager.state(&id).unwrap();
    assert_eq!(state.lifecycle, Lifecycle::Connected);
    assert_eq!(state.reason.unwrap().code(), IDENTITY_CHANGED_CODE);
    assert_eq!(lock(&rig.store.identities)[&id].model, "M3");
    rig.manager.shutdown(WAIT);
    for installed in &units {
        simulated::uninstall(installed.descriptor());
    }
}

// ---- limit and configuration changes ----------------------------------------------------------

#[test]
fn the_connection_limit_counts_remote_and_usb_devices_together() {
    let usb = simulated::install(SimulatedUnit {
        pacing: Pacing::RealTime,
        ..SimulatedUnit::new("limit-usb", Profile::Minimal)
    })
    .unwrap();
    let usb_id = DeviceId::parse("simulated:sn:SIM-limit-usb").unwrap();
    let (server, _) = port_off();
    let id = id_of("limit");
    let rig = rig(
        1,
        vec![source("limit", server.port())],
        MemoryStore::default(),
    );
    rig.manager.devices().scan_now();
    rig.manager.connect(&usb_id).unwrap();
    assert_eq!(
        rig.manager.connect(&id),
        Err(ConnectionError::LimitReached { limit: 1 })
    );
    rig.manager.disconnect(&usb_id).unwrap();
    assert!(matches!(
        rig.manager.connect(&id),
        Err(ConnectionError::ReconnectingAfter(_))
    ));
    assert_eq!(
        rig.manager.connect(&usb_id),
        Err(ConnectionError::LimitReached { limit: 1 })
    );
    rig.manager.shutdown(WAIT);
    simulated::uninstall(usb.descriptor());
}

#[test]
fn a_change_that_reaches_an_owned_source_is_refused() {
    let (server, _) = port_off();
    let rig = rig(2, Vec::new(), MemoryStore::default());
    // The configuration as the facade sees it; the stub driver stands for the protocol.
    let mut entry = SdrRemoteSource::new("cfg", "Roof", STUB.as_str(), "127.0.0.1", server.port());
    entry.reconnect.initial_interval_ms = 1_000;
    let mut free = SdrRemoteSource::new("free", "Free", STUB.as_str(), "127.0.0.1", 9);
    free.reconnect.initial_interval_ms = 1_000;
    let current = Sdr {
        remote_sources: vec![entry.clone(), free.clone()],
        ..Sdr::default()
    };
    rig.sources.set(RemoteSource::all_from_config(&current));
    rig.manager.devices().scan_now();
    let id = id_of("cfg");
    assert!(matches!(
        rig.manager.connect(&id),
        Err(ConnectionError::ReconnectingAfter(_))
    ));
    let with = |change: &dyn Fn(&mut SdrRemoteSource)| {
        let mut candidate = current.clone();
        change(&mut candidate.remote_sources[0]);
        rig.manager.check_remote_sources(&current, &candidate)
    };
    // Name and policy apply at once; the source nobody owns changes freely.
    assert_eq!(with(&|s| s.name = "Renamed".to_owned()), Ok(()));
    assert_eq!(with(&|s| s.reconnect.max_interval_ms = 3_600_000), Ok(()));
    let mut candidate = current.clone();
    candidate.remote_sources[1].host = "10.0.0.9".to_owned();
    assert_eq!(
        rig.manager.check_remote_sources(&current, &candidate),
        Ok(())
    );
    let in_use = Err(ConnectionError::RemoteSourceInUse {
        device: id.as_str().to_owned(),
    });
    assert_eq!(with(&|s| s.host = "10.0.0.9".to_owned()), in_use);
    assert_eq!(with(&|s| s.port = 1), in_use);
    assert_eq!(with(&|s| s.connect_timeout_ms = 1_000), in_use);
    assert_eq!(with(&|s| s.protocol = "simulated".to_owned()), in_use);
    let mut removed = current.clone();
    removed.remote_sources.remove(0);
    assert_eq!(rig.manager.check_remote_sources(&current, &removed), in_use);
    assert_eq!(
        ConnectionError::RemoteSourceInUse {
            device: id.as_str().to_owned()
        }
        .code(),
        "device.remote_source_in_use"
    );
    // Once disconnected, anything goes.
    rig.manager.disconnect(&id).unwrap();
    assert_eq!(rig.manager.check_remote_sources(&current, &removed), Ok(()));
    rig.manager.shutdown(WAIT);
}

/// Advances the clock until the worker publishes settings that satisfy `want`.
fn wait_settings(rig: &Rig, id: &DeviceId, want: impl Fn(&DeviceSettings) -> bool) {
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        rig.clock.advance(Duration::from_secs(1));
        thread::sleep(Duration::from_millis(5));
        for event in rig.drain() {
            if let ConnectionEvent::SettingsChanged { id: i, settings } = event
                && &i == id
                && want(&settings)
            {
                return;
            }
        }
    }
    panic!("timed out waiting for the settings of {id}");
}

#[test]
fn a_spyserver_controlled_by_another_client_is_followed_then_handed_over() {
    use swr_sdr_hal::testing::spyserver_server::{SpyServerHost, SpyServerScript};
    let host = SpyServerHost::start(SpyServerScript {
        can_control: false,
        ..SpyServerScript::rtlsdr()
    })
    .unwrap();
    let mut source = RemoteSource::new("spy", DriverId::SpyServer, "127.0.0.1", host.port());
    source.endpoint.connect_timeout = Duration::from_secs(2);
    let id = DeviceId::remote(DriverId::SpyServer, "spy");
    let rig = rig(1, vec![source], MemoryStore::default());
    rig.manager.connect(&id).unwrap();
    // The controller retunes: the station follows and publishes, without storing.
    host.set_sync(false, 20, 145_800_000);
    wait_settings(&rig, &id, |s| s.frequency == Hertz(145_800_000));
    assert!(!lock(&rig.store.settings).contains_key(&id));
    let wanted = DeviceSettings {
        frequency: Hertz(137_100_000),
        sample_rate: SamplesPerSecond(1_200_000),
        bandwidth: None,
        gain: GainMode::Stages(vec![StageGain {
            stage: "gain".to_owned(),
            level: GainLevel::Index(12),
        }]),
        agc: AgcSetting::Off,
        bias_tee: false,
        format: SampleFormat::Cs16,
        device_settings: Vec::new(),
    };
    assert_eq!(
        rig.manager.configure(&id, &wanted),
        Err(ConnectionError::Driver(SdrHalError::ReadOnly))
    );
    // The controller leaves: the station takes control and re-applies its settings.
    host.set_sync(true, 20, 145_800_000);
    wait_settings(&rig, &id, |s| {
        s.frequency == Hertz(137_100_000) && s.sample_rate == SamplesPerSecond(1_200_000)
    });
    assert!(host.wait_until(WAIT, |h| h.commands().contains(&(101, 137_100_000))));
    rig.manager.shutdown(WAIT);
}
