// SPDX-License-Identifier: GPL-3.0-or-later

//! Connection management: the only code that opens SDR devices
//! (`docs/modules/swr-device.md#connection-management`).
//!
//! Each connected device is owned by one worker thread (`swr-dev-<n>`) that makes every control
//! call of the device contract, in the order the commands arrive on its bounded queue. Callers
//! (any thread, the API through the blocking pool) wait for the reply with a timeout; a driver
//! call that does not return in time makes the device `Error` and never holds back another
//! device. The stream reader goes to the holder of the device's single stream lease, read on the
//! holder's own thread ([`crate::stream`]).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use swr_config::Sdr;
use swr_core::{
    DegradationLevel, DegradationState, EventBus, IqBlock, LoadInput, PerformanceProfile,
    StateReason, ThreadManager,
};
use swr_sdr_hal::contract::{
    AgcSetting, Capabilities, ConnectionState, DeviceSettings, DeviceStatus, GainMode, Hertz,
    Operation, SamplesPerSecond, StreamError, validate_settings,
};
use swr_sdr_hal::{Device, SdrHalError};

use crate::acquisition::{
    self, AcquisitionSettings, AcquisitionShared, AcquisitionStatus, AcquisitionThread,
    AttachError, SubscriberSpec,
};
use crate::bias_tee::{self, BiasTeePolicy, BiasTeeRefusal, BiasTeeStatus, ChangeOrigin};
use crate::clock::{Clock, SystemClock};
use crate::discovery::{DeviceManager, Usage};
use crate::error::{
    ABSENT_CODE, AMBIGUOUS_CODE, ConnectionError, IDENTITY_CHANGED_CODE,
    IDENTITY_INCOMPATIBLE_CODE, NOT_RESPONDING_CODE,
};
use crate::events::{ConnectionEvent, StatusSnapshot};
use crate::identity::{DeviceEntry, DeviceId};
use crate::lifecycle::{DeviceState, Lifecycle};
use crate::reconnect::{self, Backoff, Candidate, MAX_INTERVAL, ReconnectPolicy};
use crate::remote::{
    MAX_REMOTE_INTERVAL, REMOTE_OPEN_MARGIN, RemoteIdentity, RemoteSource, Retry, retry_of_reason,
};
use crate::stream::{LeaseShared, StreamLease, StreamStats};

macro_rules! sdr_log {
    ($level:ident, $($arg:tt)+) => {
        ::tracing::$level!(category = "SDR", $($arg)+)
    };
}

macro_rules! acquisition_log {
    ($level:ident, $($arg:tt)+) => {
        ::tracing::$level!(category = "Acquisition", $($arg)+)
    };
}

/// Default limit of simultaneously connected devices.
pub const DEFAULT_MAX_CONNECTED: usize = 1;
/// Default capacity of the command queue of a device.
pub const DEFAULT_COMMAND_QUEUE: usize = 16;
/// Default wait for the reply of a command.
pub const DEFAULT_COMMAND_TIMEOUT: Duration = Duration::from_secs(5);
/// Default wait for a device to open.
pub const DEFAULT_OPEN_TIMEOUT: Duration = Duration::from_secs(10);
/// Default interval of the status snapshots (and of the status probe of an open device).
pub const DEFAULT_STATUS_INTERVAL: Duration = Duration::from_secs(1);
/// Shortest status interval accepted.
pub const MIN_STATUS_INTERVAL: Duration = Duration::from_millis(100);
/// Longest real-time wait of a worker between two checks of its clock.
pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_millis(100);
/// Extra wait, beyond one read timeout, for the acquisition thread to end when its stream stops.
const ACQUISITION_JOIN_MARGIN: Duration = Duration::from_secs(2);
/// Successful enumerations in a row that must miss an open device before it counts as lost.
pub const MISSING_SCANS_FOR_LOSS: u32 = 2;

/// How connection management runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConnectionSettings {
    /// Limit of simultaneously connected devices (at least 1).
    pub max_connected: usize,
    /// Capacity of the command queue of each device.
    pub command_queue: usize,
    /// Wait for the reply of a command; beyond it the device is reported `Error`.
    pub command_timeout: Duration,
    /// Wait for a device to open.
    pub open_timeout: Duration,
    /// Interval of the status snapshots and of the status probe of an open device.
    pub status_interval: Duration,
    /// Longest real-time wait of a worker between two checks of its clock and its stream.
    pub poll_interval: Duration,
    /// How the acquisition stage of each stream runs (block size and pool from the profile).
    pub acquisition: AcquisitionSettings,
    /// Reconnection policy of a device without a stored entry.
    pub reconnect: ReconnectPolicy,
}

impl ConnectionSettings {
    /// Settings from the `sdr` section: the limit of connected devices; the rest is fixed.
    #[must_use]
    pub fn from_config(sdr: &Sdr) -> Self {
        Self {
            max_connected: usize::try_from(sdr.max_connected_devices)
                .unwrap_or(DEFAULT_MAX_CONNECTED)
                .max(1),
            ..Self::default()
        }
    }

    /// The same with the block size and pool of the performance profile.
    #[must_use]
    pub fn with_profile(self, profile: &PerformanceProfile) -> Self {
        Self {
            acquisition: AcquisitionSettings::from_profile(profile),
            ..self
        }
    }

    fn bounded(self) -> Self {
        Self {
            max_connected: self.max_connected.max(1),
            command_queue: self.command_queue.max(1),
            status_interval: self.status_interval.max(MIN_STATUS_INTERVAL),
            poll_interval: self.poll_interval.max(Duration::from_millis(1)),
            reconnect: self.reconnect.bounded(),
            acquisition: self.acquisition.bounded(),
            ..self
        }
    }
}

impl Default for ConnectionSettings {
    fn default() -> Self {
        Self {
            max_connected: DEFAULT_MAX_CONNECTED,
            command_queue: DEFAULT_COMMAND_QUEUE,
            command_timeout: DEFAULT_COMMAND_TIMEOUT,
            open_timeout: DEFAULT_OPEN_TIMEOUT,
            status_interval: DEFAULT_STATUS_INTERVAL,
            poll_interval: DEFAULT_POLL_INTERVAL,
            acquisition: AcquisitionSettings::default(),
            reconnect: ReconnectPolicy::default(),
        }
    }
}

/// What is stored for one device in the `sdr` section.
#[derive(Clone, Debug, PartialEq)]
pub struct StoredDevice {
    /// Connect the device when the application starts.
    pub connect_at_startup: bool,
    /// Reconnection policy of the device.
    pub reconnect: ReconnectPolicy,
    /// Last settings applied, re-applied when the device opens (Bias-T always off: it has its own
    /// field).
    pub settings: Option<DeviceSettings>,
    /// The operator's Bias-T choice: `true` only after the operator switched it on. Applied when
    /// the device connects and reconnects (`docs/modules/swr-device.md#bias-t-policy`).
    pub bias_tee: bool,
}

/// Where connection management keeps its per-device entries. The application's implementation
/// is [`crate::ConfigDeviceStore`], over `swr-config`.
pub trait DeviceStore: Send + Sync + std::fmt::Debug {
    /// The entry of a device, when it has one.
    fn device(&self, id: &DeviceId) -> Option<StoredDevice>;

    /// Devices to connect at startup.
    fn startup_devices(&self) -> Vec<DeviceId>;

    /// Records the settings applied to a device (Bias-T is never stored with them). Failures are
    /// logged by the store; the device keeps working.
    fn save_settings(&self, id: &DeviceId, settings: &DeviceSettings);

    /// Records the operator's Bias-T choice of a device, after a command of the operator changed
    /// it. Failures are logged by the store; the device keeps working.
    fn save_bias_tee(&self, id: &DeviceId, enabled: bool);

    /// The server identity last seen on a remote source (ADR-034 decision 3); `None` before its
    /// first connection. A store without remote sources has none.
    fn remote_identity(&self, id: &DeviceId) -> Option<RemoteIdentity> {
        let _ = id;
        None
    }

    /// Records the server identity of a remote source; called only when it changed. Failures are
    /// logged by the store; the device keeps working.
    fn save_remote_identity(&self, id: &DeviceId, identity: &RemoteIdentity) {
        let _ = (id, identity);
    }
}

type Reply<T> = SyncSender<Result<T, ConnectionError>>;

/// Who reads the stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Consumer {
    Acquisition,
    Lease,
}

/// A command to a device worker.
enum Command {
    Configure(DeviceSettings, Reply<DeviceSettings>),
    SetFrequency(Hertz, Reply<Hertz>),
    SetSampleRate(SamplesPerSecond, Reply<SamplesPerSecond>),
    SetBandwidth(Option<Hertz>, Reply<Option<Hertz>>),
    SetGain(GainMode, Reply<GainMode>),
    SetAgc(AgcSetting, Reply<AgcSetting>),
    SetBiasTee(bool, Reply<bool>),
    StartStream(Consumer, Reply<Option<StreamLease>>),
    StopStream(Reply<()>),
    Capabilities(Reply<Capabilities>),
    Status(Reply<DeviceStatus>),
    Disconnect(Reply<()>),
    /// Something changed (lease released, reader ended): check now.
    Wake,
    Shutdown,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// State of a device shared by its worker and the callers.
#[derive(Debug)]
struct Shared {
    state: Mutex<SharedState>,
    acquisition: Arc<AcquisitionShared>,
}

#[derive(Debug, Clone)]
struct SharedState {
    state: DeviceState,
    settings: Option<DeviceSettings>,
    attempts: u32,
    /// When the next reconnection attempt is due, on the manager's clock; `None` when none waits.
    next_due: Option<Duration>,
    snapshot: Option<Arc<StatusSnapshot>>,
    /// Support, state and choice of the Bias-T, kept up to date by the worker.
    bias_tee: BiasTeeStatus,
}

/// Set once by a worker when it has released everything.
#[derive(Debug, Default)]
struct Done {
    done: Mutex<bool>,
    signal: Condvar,
}

impl Done {
    fn set(&self) {
        *lock(&self.done) = true;
        self.signal.notify_all();
    }

    fn wait_until(&self, deadline: Instant) -> bool {
        let mut done = lock(&self.done);
        while !*done {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            done = self
                .signal
                .wait_timeout(done, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        true
    }
}

/// The capabilities last read from a unit, and when. Kept after the unit is released, so that the
/// interface can show them for a device that is not open (labeled as the last known).
#[derive(Clone, Debug, PartialEq)]
pub struct CachedCapabilities {
    /// What the driver reported, at the revision last seen.
    pub capabilities: Arc<Capabilities>,
    /// When they were read.
    pub observed_at: SystemTime,
    /// What the server of a remote source reported about its receiver when they were read (a
    /// probe included); `None` for a device on USB.
    pub identity: Option<RemoteIdentity>,
}

#[derive(Debug)]
struct WorkerHandle {
    generation: u64,
    commands: SyncSender<Command>,
    done: Arc<Done>,
}

/// A device known to connection management: owned while it has a worker; `Lost` or `Failed`
/// without one.
#[derive(Debug)]
struct Slot {
    shared: Arc<Shared>,
    worker: Option<WorkerHandle>,
}

struct Inner {
    devices: DeviceManager,
    settings: ConnectionSettings,
    clock: Arc<dyn Clock>,
    store: Option<Arc<dyn DeviceStore>>,
    threads: ThreadManager,
    events: EventBus<ConnectionEvent>,
    snapshots: EventBus<Arc<StatusSnapshot>>,
    table: Mutex<HashMap<DeviceId, Slot>>,
    /// The capabilities last read from each unit, kept after it is released.
    cache: Mutex<HashMap<DeviceId, CachedCapabilities>>,
    closing: AtomicBool,
    generations: AtomicU64,
    /// The load signal input and the degradation level, once bound (task 059).
    load: Mutex<LoadBinding>,
}

/// Where the processing load of the devices goes and where the level comes from.
#[derive(Debug, Default)]
struct LoadBinding {
    input: Option<LoadInput>,
    degradation: Option<DegradationState>,
    /// The processing load of each owned device, by worker generation.
    per_device: HashMap<u64, u8>,
}

impl LoadBinding {
    /// Records the load of one device and publishes the highest of all devices.
    fn set(&mut self, generation: u64, load: Option<u8>) {
        match load {
            Some(load) => {
                self.per_device.insert(generation, load);
            }
            None => {
                self.per_device.remove(&generation);
            }
        }
        if let Some(input) = &self.input {
            input.set(self.per_device.values().copied().max());
        }
    }
}

/// Connection management over a [`DeviceManager`]. Cloning shares it.
#[derive(Clone)]
pub struct ConnectionManager {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for ConnectionManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectionManager")
            .field("settings", &self.inner.settings)
            .field("devices", &lock(&self.inner.table).len())
            .finish_non_exhaustive()
    }
}

impl ConnectionManager {
    /// Connection management of the devices `devices` lists, with the system clock.
    #[must_use]
    pub fn new(
        devices: DeviceManager,
        settings: ConnectionSettings,
        store: Option<Arc<dyn DeviceStore>>,
    ) -> Self {
        Self::with_clock(devices, settings, store, Arc::new(SystemClock::new()))
    }

    /// The same with the given clock (tests drive reconnection and snapshots with a
    /// [`crate::ManualClock`]).
    #[must_use]
    pub fn with_clock(
        devices: DeviceManager,
        settings: ConnectionSettings,
        store: Option<Arc<dyn DeviceStore>>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self::with_threads(devices, settings, store, clock, ThreadManager::new())
    }

    /// The same with the thread manager that creates the acquisition threads (the composition
    /// root passes the application's, so that they are listed and stopped with the others).
    #[must_use]
    pub fn with_threads(
        devices: DeviceManager,
        settings: ConnectionSettings,
        store: Option<Arc<dyn DeviceStore>>,
        clock: Arc<dyn Clock>,
        threads: ThreadManager,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                devices,
                settings: settings.bounded(),
                clock,
                store,
                threads,
                events: EventBus::new(),
                snapshots: EventBus::new(),
                table: Mutex::new(HashMap::new()),
                cache: Mutex::new(HashMap::new()),
                closing: AtomicBool::new(false),
                generations: AtomicU64::new(0),
                load: Mutex::new(LoadBinding::default()),
            }),
        }
    }

    /// Binds the backpressure policy (task 059): the processing load the devices measure goes to
    /// `input` (the monitor's input of the load signal), and the strides of the taps follow the
    /// level of `degradation`. Until bound, the load is only in the status and every stride is 1.
    pub fn bind_load(&self, input: LoadInput, degradation: DegradationState) {
        let mut binding = lock(&self.inner.load);
        input.set(binding.per_device.values().copied().max());
        binding.input = Some(input);
        binding.degradation = Some(degradation);
    }

    /// The device list this manager connects from.
    #[must_use]
    pub fn devices(&self) -> &DeviceManager {
        &self.inner.devices
    }

    /// The settings the manager runs with.
    #[must_use]
    pub fn settings(&self) -> ConnectionSettings {
        self.inner.settings
    }

    /// The bus of state changes, settings changes and reconnection attempts.
    #[must_use]
    pub fn events(&self) -> &EventBus<ConnectionEvent> {
        &self.inner.events
    }

    /// The bus of status snapshots, published by each owned device at the status interval.
    #[must_use]
    pub fn snapshots(&self) -> &EventBus<Arc<StatusSnapshot>> {
        &self.inner.snapshots
    }

    /// Life-cycle state of a device: its own when the manager knows it, `Detected` when it is only
    /// listed, `None` when it is neither.
    #[must_use]
    pub fn state(&self, id: &DeviceId) -> Option<DeviceState> {
        if let Some(slot) = lock(&self.inner.table).get(id) {
            return Some(lock(&slot.shared.state).state.clone());
        }
        self.inner
            .devices
            .list()
            .device(id)
            .map(|_| DeviceState::new(Lifecycle::Detected))
    }

    /// The last status snapshot of a device the manager knows, with its current state. Never
    /// waits for the device.
    #[must_use]
    pub fn status(&self, id: &DeviceId) -> Option<StatusSnapshot> {
        let shared = Arc::clone(&lock(&self.inner.table).get(id)?.shared);
        let state = lock(&shared.state).clone();
        let mut snapshot = state
            .snapshot
            .as_deref()
            .cloned()
            .unwrap_or(StatusSnapshot {
                id: id.clone(),
                state: state.state.clone(),
                settings: None,
                stream: StreamStats::default(),
                device: None,
                bias_tee: state.bias_tee.clone(),
                reconnect_attempts: 0,
                at: self.inner.clock.now(),
            });
        snapshot.state = state.state;
        snapshot.bias_tee = state.bias_tee;
        snapshot.settings = state.settings;
        snapshot.reconnect_attempts = state.attempts;
        snapshot.stream = StreamStats {
            throughput: snapshot.stream.throughput,
            ..shared.acquisition.counters.stats()
        };
        Some(snapshot)
    }

    /// Time left until the next reconnection attempt of a device that is waiting for one; `None`
    /// when the device is not reconnecting or an attempt is running. Never waits for the device.
    #[must_use]
    pub fn next_attempt_in(&self, id: &DeviceId) -> Option<Duration> {
        let shared = Arc::clone(&lock(&self.inner.table).get(id)?.shared);
        let due = lock(&shared.state).next_due?;
        Some(due.saturating_sub(self.inner.clock.now()))
    }

    /// Status of the acquisition stage of a device the manager knows (owned, lost or failed):
    /// state, native format, counters, block pool and subscribers. `None` when the manager does
    /// not know the device. Never waits for the device.
    #[must_use]
    pub fn acquisition(&self, id: &DeviceId) -> Option<AcquisitionStatus> {
        let shared = Arc::clone(&lock(&self.inner.table).get(id)?.shared);
        let throughput = lock(&shared.state)
            .snapshot
            .as_ref()
            .and_then(|s| s.stream.throughput);
        let stream = StreamStats {
            throughput,
            ..shared.acquisition.counters.stats()
        };
        Some(shared.acquisition.status(stream))
    }

    /// Attaches a consumer to the samples of a connected device: it receives every block the
    /// acquisition stage reads, in the native format of the driver, through its own bounded queue
    /// (`spec`). Attaching and detaching (dropping the receiver) never stall acquisition; a full
    /// queue loses blocks for this consumer only, reported by `Received::lost` and its counters.
    /// The subscription lasts while the device is owned, across streams and reconnections; the
    /// receiver sees `Closed` once the device is released.
    ///
    /// # Errors
    ///
    /// `NotConnected` (not owned, or released), `SubscriberLimit`, `InvalidSubscription` (a
    /// capacity of 0).
    pub fn subscribe(
        &self,
        id: &DeviceId,
        spec: &SubscriberSpec,
    ) -> Result<swr_core::Receiver<IqBlock>, ConnectionError> {
        let shared = {
            let table = lock(&self.inner.table);
            let slot = table.get(id).ok_or(ConnectionError::NotConnected)?;
            if slot.worker.is_none() {
                return Err(ConnectionError::NotConnected);
            }
            Arc::clone(&slot.shared)
        };
        shared
            .acquisition
            .hub
            .attach(spec)
            .map_err(|error| match error {
                AttachError::Limit(limit) => ConnectionError::SubscriberLimit { limit },
                AttachError::InvalidCapacity => ConnectionError::InvalidSubscription,
                AttachError::Closed => ConnectionError::NotConnected,
            })
    }

    /// The Bias-T of a device: its support and limits, its state with where it comes from, and
    /// the operator's choice kept in the configuration. A device that is listed but not open
    /// reports an unknown capability and state. `None` when the device is neither owned nor
    /// listed. Never waits for the device.
    #[must_use]
    pub fn bias_tee(&self, id: &DeviceId) -> Option<BiasTeeStatus> {
        if let Some(slot) = lock(&self.inner.table).get(id) {
            return Some(lock(&slot.shared.state).bias_tee.clone());
        }
        self.inner.devices.list().device(id)?;
        let choice = self
            .inner
            .store
            .as_ref()
            .and_then(|store| store.device(id))
            .is_some_and(|stored| stored.bias_tee);
        Some(BiasTeeStatus::unknown(choice))
    }

    /// Devices stored with `connectAtStartup`.
    #[must_use]
    pub fn startup_devices(&self) -> Vec<DeviceId> {
        self.inner
            .store
            .as_ref()
            .map(|store| store.startup_devices())
            .unwrap_or_default()
    }

    /// Devices the manager owns now (connecting, connected, streaming or reconnecting).
    #[must_use]
    pub fn connected(&self) -> Vec<DeviceId> {
        let table = lock(&self.inner.table);
        let mut ids: Vec<DeviceId> = table
            .iter()
            .filter(|(_, slot)| slot.worker.is_some())
            .map(|(id, _)| id.clone())
            .collect();
        ids.sort();
        ids
    }

    /// `Connect`: opens a listed device and owns it. Waits until it is open (at most the open
    /// timeout). The stored settings of the device, if any, are applied with the Bias-T off.
    ///
    /// # Errors
    ///
    /// `NotListed`, `AlreadyConnected` (a second connect), `LimitReached`, `ShuttingDown`,
    /// `NotResponding` (the open did not finish in time; the device becomes `Connected` when it
    /// does), or the driver's error (`sdr.device_busy`, `sdr.permission_denied`, …), which also
    /// leaves the device `Failed` with that reason. No automatic retry follows a failed open of a
    /// device found by Discovery.
    ///
    /// A remote source (task 280) whose open meets a network failure keeps its worker and its
    /// slot and becomes `Reconnecting`, retried by its policy: `ReconnectingAfter` carries the
    /// cause. Its final failures (protocol, driver not compiled) leave it `Failed`.
    pub fn connect(&self, id: &DeviceId) -> Result<(), ConnectionError> {
        self.connect_with(id, false, false)
    }

    /// [`connect`](Self::connect) made by the station itself (start-up, the source connector of
    /// an instance), not by the operator: a remote source whose server now serves a receiver
    /// that refuses the stored settings is not accepted, it is retried (ADR-034 decision 3).
    /// For a device found by Discovery it is the same as `connect`.
    ///
    /// # Errors
    ///
    /// As [`connect`](Self::connect).
    pub fn connect_automatic(&self, id: &DeviceId) -> Result<(), ConnectionError> {
        self.connect_with(id, false, true)
    }

    /// `Connect` for a device that is listed and not owned (`Detected`), and nothing for a device in
    /// any other state: a connecting, connected, reconnecting, lost or failed device is left as it
    /// is, and a failed open is not retried here. `Ok(true)` when the device was connected now.
    /// For a reception that needs its receiver (task 234, ADR-023): the stored settings apply as
    /// at any connect, and the Bias-T follows the operator's stored choice only.
    ///
    /// # Errors
    ///
    /// As [`connect`](Self::connect), when the device was `Detected` and the open failed.
    pub fn connect_if_detected(&self, id: &DeviceId) -> Result<bool, ConnectionError> {
        if self
            .state(id)
            .is_some_and(|state| state.lifecycle == Lifecycle::Detected)
        {
            self.connect_automatic(id).map(|()| true)
        } else {
            Ok(false)
        }
    }

    #[allow(clippy::too_many_lines)] // one sequence under the table lock: check, build, spawn, insert
    fn connect_with(
        &self,
        id: &DeviceId,
        probe: bool,
        automatic: bool,
    ) -> Result<(), ConnectionError> {
        let inner = &self.inner;
        if inner.closing.load(Ordering::Acquire) {
            return Err(ConnectionError::ShuttingDown);
        }
        let list = inner.devices.list();
        let entry = list.device(id).ok_or(ConnectionError::NotListed)?;
        // A probe never carries the stored configuration: it must not apply settings or switch
        // the Bias-T on.
        let stored = (!probe)
            .then(|| inner.store.as_ref().and_then(|s| s.device(id)))
            .flatten();
        let bias_choice = stored.as_ref().is_some_and(|s| s.bias_tee);
        // A remote source: its policy and its open wait come from its entry (ADR-034).
        let remote = entry
            .is_remote()
            .then(|| inner.devices.remote_source(id))
            .flatten();
        let open_timeout = remote
            .as_ref()
            .map_or(inner.settings.open_timeout, |source| {
                source
                    .endpoint
                    .connect_timeout
                    .saturating_add(REMOTE_OPEN_MARGIN)
            });
        let policy = match (&remote, &stored) {
            (Some(source), _) => source.policy,
            (None, Some(stored)) => stored.reconnect.bounded(),
            (None, None) => inner.settings.reconnect,
        };
        let (opened, shared) = {
            let mut table = lock(&inner.table);
            if table.get(id).is_some_and(|slot| slot.worker.is_some()) {
                return Err(ConnectionError::AlreadyConnected);
            }
            let owned = table.values().filter(|s| s.worker.is_some()).count();
            if owned >= inner.settings.max_connected {
                return Err(ConnectionError::LimitReached {
                    limit: inner.settings.max_connected,
                });
            }
            let previous = table.get(id).map_or(Lifecycle::Detected, |s| {
                lock(&s.shared.state).state.lifecycle
            });
            let shared = Arc::new(Shared {
                state: Mutex::new(SharedState {
                    state: DeviceState::new(Lifecycle::Connecting),
                    settings: None,
                    attempts: 0,
                    next_due: None,
                    snapshot: None,
                    bias_tee: BiasTeeStatus::unknown(bias_choice),
                }),
                acquisition: AcquisitionShared::new(&inner.settings.acquisition),
            });
            let generation = inner.generations.fetch_add(1, Ordering::Relaxed) + 1;
            let (commands, receiver) = sync_channel(inner.settings.command_queue);
            let (opened_tx, opened) = sync_channel(1);
            let done = Arc::new(Done::default());
            let worker = Worker {
                inner: Arc::clone(inner),
                id: id.clone(),
                entry: (**entry).clone(),
                shared: Arc::clone(&shared),
                generation,
                commands: receiver,
                waker: commands.clone(),
                device: None,
                stream: None,
                applied: None,
                bias: BiasTeePolicy::new(bias_choice),
                stored_settings: stored.as_ref().and_then(|s| s.settings.clone()),
                policy,
                limit: if entry.is_remote() {
                    MAX_REMOTE_INTERVAL
                } else {
                    MAX_INTERVAL
                },
                remote: entry.is_remote(),
                automatic,
                warning: None,
                opened_once: false,
                backoff: None,
                next_snapshot: Duration::ZERO,
                last_rate: None,
                losses: LossLog::default(),
                dropping: false,
                capabilities: None,
                probe,
                exit: None,
            };
            let worker_done = Arc::clone(&done);
            thread::Builder::new()
                .name(format!("swr-dev-{generation}"))
                .spawn(move || worker.run(&opened_tx, &worker_done))
                .map_err(|error| {
                    sdr_log!(error, device = id.as_str(), %error, "cannot start the device worker");
                    ConnectionError::Driver(SdrHalError::DriverUnavailable)
                })?;
            table.insert(
                id.clone(),
                Slot {
                    shared: Arc::clone(&shared),
                    worker: Some(WorkerHandle {
                        generation,
                        commands,
                        done,
                    }),
                },
            );
            publish_state(
                inner,
                id,
                previous,
                &DeviceState::new(Lifecycle::Connecting),
            );
            (opened, shared)
        };
        match opened.recv_timeout(open_timeout) {
            Ok(result) => result,
            Err(RecvTimeoutError::Timeout) => {
                not_responding(inner, id, &shared, Operation::Connect);
                Err(ConnectionError::NotResponding {
                    operation: Operation::Connect,
                })
            }
            Err(RecvTimeoutError::Disconnected) => Err(ConnectionError::NotConnected),
        }
    }

    /// The check the configuration facade runs before it saves `sdr.remoteSources` (ADR-034
    /// decision 1): a source nobody owns may change or go; an owned source may change its name
    /// and its reconnection policy (applied at once); removing it or changing its host, port,
    /// protocol, timeouts or options is refused until the operator disconnects it.
    ///
    /// # Errors
    ///
    /// `RemoteSourceInUse` (`device.remote_source_in_use`, class conflict) naming the first
    /// owned source the change reaches.
    pub fn check_remote_sources(
        &self,
        current: &Sdr,
        candidate: &Sdr,
    ) -> Result<(), ConnectionError> {
        let after = RemoteSource::all_from_config(candidate);
        let table = lock(&self.inner.table);
        for source in RemoteSource::all_from_config(current) {
            let id = source.device_id();
            if table.get(&id).is_none_or(|slot| slot.worker.is_none()) {
                continue;
            }
            let kept = after
                .iter()
                .find(|other| other.device_id() == id)
                .is_some_and(|other| !source.connection_differs(other));
            if !kept {
                return Err(ConnectionError::RemoteSourceInUse {
                    device: id.as_str().to_owned(),
                });
            }
        }
        Ok(())
    }

    /// `Disconnect`: stops the stream, releases the device and cancels a reconnection in
    /// progress. A device that is not owned is forgotten (`Lost` and `Failed` become
    /// `Detected`); disconnecting a device that is neither owned nor known succeeds.
    ///
    /// # Errors
    ///
    /// `QueueFull`, `NotResponding`.
    pub fn disconnect(&self, id: &DeviceId) -> Result<(), ConnectionError> {
        {
            let mut table = lock(&self.inner.table);
            match table.get(id) {
                None => return Ok(()),
                Some(slot) if slot.worker.is_none() => {
                    if let Some(slot) = table.remove(id) {
                        let previous = lock(&slot.shared.state).state.lifecycle;
                        publish_state(
                            &self.inner,
                            id,
                            previous,
                            &DeviceState::new(Lifecycle::Detected),
                        );
                    }
                    return Ok(());
                }
                Some(_) => {}
            }
        }
        match self.call(id, Operation::Disconnect, Command::Disconnect) {
            Err(ConnectionError::NotConnected) => Ok(()),
            other => other,
        }
    }

    /// `Configure`: applies a complete set of settings and returns those applied.
    ///
    /// # Errors
    ///
    /// The driver's error, `NotConnected`, `Reconnecting`, `QueueFull`, `NotResponding`.
    pub fn configure(
        &self,
        id: &DeviceId,
        settings: &DeviceSettings,
    ) -> Result<DeviceSettings, ConnectionError> {
        let settings = settings.clone();
        self.call(id, Operation::Configure, |reply| {
            Command::Configure(settings, reply)
        })
    }

    /// `SetFrequency`.
    ///
    /// # Errors
    ///
    /// As [`ConnectionManager::configure`].
    pub fn set_frequency(&self, id: &DeviceId, value: Hertz) -> Result<Hertz, ConnectionError> {
        self.call(id, Operation::SetFrequency, |reply| {
            Command::SetFrequency(value, reply)
        })
    }

    /// `SetSampleRate`.
    ///
    /// # Errors
    ///
    /// As [`ConnectionManager::configure`].
    pub fn set_sample_rate(
        &self,
        id: &DeviceId,
        value: SamplesPerSecond,
    ) -> Result<SamplesPerSecond, ConnectionError> {
        self.call(id, Operation::SetSampleRate, |reply| {
            Command::SetSampleRate(value, reply)
        })
    }

    /// `SetBandwidth`.
    ///
    /// # Errors
    ///
    /// As [`ConnectionManager::configure`].
    pub fn set_bandwidth(
        &self,
        id: &DeviceId,
        value: Option<Hertz>,
    ) -> Result<Option<Hertz>, ConnectionError> {
        self.call(id, Operation::SetBandwidth, |reply| {
            Command::SetBandwidth(value, reply)
        })
    }

    /// `SetGain`.
    ///
    /// # Errors
    ///
    /// As [`ConnectionManager::configure`].
    pub fn set_gain(&self, id: &DeviceId, value: &GainMode) -> Result<GainMode, ConnectionError> {
        let value = value.clone();
        self.call(id, Operation::SetGain, |reply| {
            Command::SetGain(value, reply)
        })
    }

    /// `SetAGC`.
    ///
    /// # Errors
    ///
    /// As [`ConnectionManager::configure`].
    pub fn set_agc(
        &self,
        id: &DeviceId,
        value: &AgcSetting,
    ) -> Result<AgcSetting, ConnectionError> {
        let value = value.clone();
        self.call(id, Operation::SetAgc, |reply| Command::SetAgc(value, reply))
    }

    /// `SetBiasTee`, the operator's command, under the Bias-T policy
    /// ([`crate::bias_tee`]): refused when the unit has no Bias-T, when the device is being
    /// reconnected or when it is not connected. The Bias-T is never switched on by anything
    /// else than this command (or a `configure` that carries it) and the choice stored by it.
    /// The choice is stored, so it is applied again when the device connects or reconnects;
    /// switching off stores that choice too.
    ///
    /// # Errors
    ///
    /// `BiasTee` (`device.bias_tee_unsupported`, `device.bias_tee_unknown`,
    /// `device.bias_tee_not_connected`), the driver's error (for example `sdr.invalid_state`
    /// while streaming on a unit that cannot change it then), `QueueFull`, `NotResponding`.
    pub fn set_bias_tee(&self, id: &DeviceId, enabled: bool) -> Result<bool, ConnectionError> {
        self.call(id, Operation::SetBiasTee, |reply| {
            Command::SetBiasTee(enabled, reply)
        })
        .map_err(|error| match error {
            ConnectionError::NotConnected => {
                bias_tee::audit_refusal(
                    id,
                    ChangeOrigin::Operator,
                    enabled,
                    BiasTeeRefusal::NotConnected,
                );
                ConnectionError::BiasTee(BiasTeeRefusal::NotConnected)
            }
            other => other,
        })
    }

    /// `StartStream` with the acquisition stage: a dedicated thread (`swr-acq-<n>`, role
    /// `acquisition`) reads the stream into pool blocks and publishes them to the consumers
    /// attached with [`ConnectionManager::subscribe`].
    ///
    /// # Errors
    ///
    /// `StreamBusy` (a stream runs already), the driver's error, `NotConnected`, `Reconnecting`,
    /// `QueueFull`, `NotResponding`.
    pub fn start_stream(&self, id: &DeviceId) -> Result<(), ConnectionError> {
        self.call(id, Operation::StartStream, |reply| {
            Command::StartStream(Consumer::Acquisition, reply)
        })
        .map(|_| ())
    }

    /// `StartStream` handing the stream lease to the caller, who reads it on its own dedicated
    /// thread instead of the acquisition stage (subscribers then receive nothing). Dropping the
    /// lease stops the stream.
    ///
    /// # Errors
    ///
    /// As [`ConnectionManager::start_stream`].
    pub fn lease_stream(&self, id: &DeviceId) -> Result<StreamLease, ConnectionError> {
        self.call(id, Operation::StartStream, |reply| {
            Command::StartStream(Consumer::Lease, reply)
        })?
        .ok_or(ConnectionError::StreamBusy)
    }

    /// `StopStream`: the lease ends (its holder reads `Ended`). Succeeds when no stream runs.
    /// While reconnecting, the stream is not resumed afterwards.
    ///
    /// # Errors
    ///
    /// `NotConnected`, `QueueFull`, `NotResponding`.
    pub fn stop_stream(&self, id: &DeviceId) -> Result<(), ConnectionError> {
        self.call(id, Operation::StopStream, Command::StopStream)
    }

    /// The capabilities last read from this unit, by a connection or a probe, or `None` when none
    /// was read since the application started. Never waits for a device and never opens one.
    #[must_use]
    pub fn cached_capabilities(&self, id: &DeviceId) -> Option<CachedCapabilities> {
        lock(&self.inner.cache).get(id).cloned()
    }

    /// Reads the capabilities of a listed device that nobody owns: opens it, reads them, releases
    /// it at once, and returns (and caches) what was read. Nothing stored for the device is
    /// applied (no settings, no Bias-T choice: the Bias-T is switched off if the unit was left
    /// powered) and nothing is persisted. No event is published for the capabilities.
    ///
    /// A device that is owned is refused (`AlreadyConnected`): its capabilities come from
    /// [`ConnectionManager::capabilities`] and the cache the connection keeps up to date, so a
    /// probe never touches a device in use, a running reception included. The probe also holds one
    /// of the `maxConnectedDevices` places while it lasts (`LimitReached` when none is free).
    ///
    /// # Errors
    ///
    /// `NotListed`, `AlreadyConnected`, `LimitReached`, `ShuttingDown`, `NotResponding`, or the
    /// driver's error (`sdr.device_busy`, `sdr.permission_denied`, …).
    pub fn probe_capabilities(&self, id: &DeviceId) -> Result<CachedCapabilities, ConnectionError> {
        self.connect_with(id, true, false)?;
        let read = self.cached_capabilities(id);
        if let Err(error) = self.disconnect(id) {
            sdr_log!(
                warn,
                device = id.as_str(),
                code = error.code(),
                "the device did not release cleanly after a capability probe"
            );
        }
        read.ok_or(ConnectionError::NotConnected)
    }

    /// `GetCapabilities`.
    ///
    /// # Errors
    ///
    /// `NotConnected`, `Reconnecting`, `QueueFull`, `NotResponding`.
    pub fn capabilities(&self, id: &DeviceId) -> Result<Capabilities, ConnectionError> {
        self.call(id, Operation::GetCapabilities, Command::Capabilities)
    }

    /// `GetDeviceStatus` from the driver, through the worker.
    ///
    /// # Errors
    ///
    /// `NotConnected`, `Reconnecting`, `QueueFull`, `NotResponding`.
    pub fn device_status(&self, id: &DeviceId) -> Result<DeviceStatus, ConnectionError> {
        self.call(id, Operation::GetDeviceStatus, Command::Status)
    }

    /// Stops every stream and releases every device, waiting at most `timeout` in total. After
    /// it, Connect is refused. A worker blocked in a driver call is not waited for beyond the
    /// timeout; it is logged.
    pub fn shutdown(&self, timeout: Duration) {
        self.inner.closing.store(true, Ordering::Release);
        let workers: Vec<(DeviceId, SyncSender<Command>, Arc<Done>)> = lock(&self.inner.table)
            .iter()
            .filter_map(|(id, slot)| {
                let worker = slot.worker.as_ref()?;
                Some((
                    id.clone(),
                    worker.commands.clone(),
                    Arc::clone(&worker.done),
                ))
            })
            .collect();
        for (_, commands, _) in &workers {
            // A full queue is fine: the worker sees the closing flag at its next wake.
            let _ = commands.try_send(Command::Shutdown);
        }
        let deadline = Instant::now() + timeout;
        for (id, _, done) in workers {
            if !done.wait_until(deadline) {
                sdr_log!(
                    warn,
                    device = id.as_str(),
                    "the device worker did not stop in time"
                );
            }
        }
    }

    /// Sends a command to the worker of `id` and waits for the reply.
    fn call<T>(
        &self,
        id: &DeviceId,
        operation: Operation,
        make: impl FnOnce(Reply<T>) -> Command,
    ) -> Result<T, ConnectionError> {
        let inner = &self.inner;
        if inner.closing.load(Ordering::Acquire) {
            return Err(ConnectionError::ShuttingDown);
        }
        let (commands, shared) = {
            let table = lock(&inner.table);
            let slot = table.get(id).ok_or(ConnectionError::NotConnected)?;
            let worker = slot.worker.as_ref().ok_or(ConnectionError::NotConnected)?;
            (worker.commands.clone(), Arc::clone(&slot.shared))
        };
        let (reply, answer) = sync_channel(1);
        match commands.try_send(make(reply)) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => return Err(ConnectionError::QueueFull),
            Err(TrySendError::Disconnected(_)) => return Err(ConnectionError::NotConnected),
        }
        match answer.recv_timeout(inner.settings.command_timeout) {
            Ok(result) => result,
            Err(RecvTimeoutError::Timeout) => {
                not_responding(inner, id, &shared, operation);
                Err(ConnectionError::NotResponding { operation })
            }
            Err(RecvTimeoutError::Disconnected) => Err(ConnectionError::NotConnected),
        }
    }
}

/// Publishes and logs a change of life-cycle state.
fn publish_state(inner: &Inner, id: &DeviceId, previous: Lifecycle, current: &DeviceState) {
    if previous == current.lifecycle {
        return;
    }
    debug_assert!(
        previous.can_become(current.lifecycle),
        "{previous} -> {}",
        current.lifecycle
    );
    let standard = current.standard();
    if let Some(reason) = &current.reason {
        sdr_log!(
            warn,
            device = id.as_str(),
            from = previous.as_str(),
            to = current.lifecycle.as_str(),
            state = standard.name(),
            code = reason.code(),
            "device state: {}",
            reason.message()
        );
    } else {
        sdr_log!(
            info,
            device = id.as_str(),
            from = previous.as_str(),
            to = current.lifecycle.as_str(),
            state = standard.name(),
            "device state"
        );
    }
    inner.events.publish(ConnectionEvent::StateChanged {
        id: id.clone(),
        previous,
        current: current.clone(),
    });
}

/// Sets the shared state and publishes the change, under the state lock so that changes are
/// published in the order they are made.
fn set_state(inner: &Inner, id: &DeviceId, shared: &Shared, state: &DeviceState) {
    let mut current = lock(&shared.state);
    let previous = current.state.lifecycle;
    current.state = state.clone();
    publish_state(inner, id, previous, state);
}

/// A command did not get its reply in time: the device is reported `Error` until its worker
/// answers again.
fn not_responding(inner: &Inner, id: &DeviceId, shared: &Shared, operation: Operation) {
    let mut current = lock(&shared.state);
    if matches!(
        current.state.lifecycle,
        Lifecycle::Connecting | Lifecycle::Connected | Lifecycle::Streaming
    ) {
        let previous = current.state.lifecycle;
        let state = DeviceState::with_reason(
            Lifecycle::Failed,
            StateReason::new(
                NOT_RESPONDING_CODE,
                format!("The SDR device did not complete {operation} in time."),
            ),
        );
        current.state = state.clone();
        publish_state(inner, id, previous, &state);
    }
}

fn reason_of(error: &SdrHalError) -> StateReason {
    StateReason::new(error.code(), error.to_string())
}

/// The state reason of a failed open.
fn failure_reason(error: &ConnectionError) -> StateReason {
    match error {
        ConnectionError::Driver(e) => reason_of(e),
        ConnectionError::ReconnectingAfter(reason) => reason.clone(),
        other => StateReason::new(other.code(), other.to_string()),
    }
}

/// How a worker ends.
enum Exit {
    /// Disconnected by the operator, or shutdown: the device is `Detected`.
    Released(Option<Reply<()>>),
    /// Lost with reconnection off.
    Lost(StateReason),
    /// The open failed.
    OpenFailed(StateReason),
}

/// A running stream: its lease and, unless the lease was handed to a caller, the acquisition
/// thread.
struct ActiveStream {
    lease: Arc<LeaseShared>,
    acquisition: Option<AcquisitionThread>,
}

/// The worker of one device: the only thread that calls its control operations.
#[allow(clippy::struct_excessive_bools)] // independent facts of one connection, not a state machine
struct Worker {
    inner: Arc<Inner>,
    id: DeviceId,
    entry: DeviceEntry,
    shared: Arc<Shared>,
    generation: u64,
    commands: Receiver<Command>,
    waker: SyncSender<Command>,
    device: Option<Box<dyn Device>>,
    stream: Option<ActiveStream>,
    applied: Option<DeviceSettings>,
    /// The Bias-T policy of the device: the operator's choice.
    bias: BiasTeePolicy,
    stored_settings: Option<DeviceSettings>,
    policy: ReconnectPolicy,
    /// Longest reconnection interval: one hour for a remote source, ten minutes otherwise.
    limit: Duration,
    /// Whether the device is a remote source (task 280).
    remote: bool,
    /// Whether the connection was made by the station (start-up, source connector), not by the
    /// operator: an incompatible receiver is then retried instead of accepted.
    automatic: bool,
    /// A warning kept while connected until the operator disconnects (`device.identity_changed`).
    warning: Option<StateReason>,
    /// Whether the device was opened at least once by this worker.
    opened_once: bool,
    backoff: Option<Backoff>,
    next_snapshot: Duration,
    last_rate: Option<(Duration, u64)>,
    /// Losses already reported in the log, and when.
    losses: LossLog,
    /// Whether a processing or recording consumer was dropping at the last assessment.
    dropping: bool,
    /// The capabilities last seen of the device (kept across reconnections), to publish a change.
    capabilities: Option<Arc<Capabilities>>,
    /// Whether this open only reads the capabilities (`probe_capabilities`): the stored settings
    /// and the stored Bias-T choice are not applied and nothing is persisted.
    probe: bool,
    exit: Option<Exit>,
}

/// Bounded-rate reporting of the sample losses in the log: the acquisition thread only counts,
/// the device worker logs the increase at most once per interval.
#[derive(Debug, Default)]
struct LossLog {
    /// Totals already reported: driver, empty pool, timing.
    reported: (u64, u64, u64),
    last: Option<Duration>,
}

impl LossLog {
    fn report(&mut self, id: &DeviceId, stream: &StreamStats, now: Duration, interval: Duration) {
        let current = (
            stream.samples_lost,
            stream.exhausted_samples,
            stream.timing_lost_samples,
        );
        if current == self.reported || self.last.is_some_and(|last| now < last + interval) {
            return;
        }
        acquisition_log!(
            warn,
            device = id.as_str(),
            driver_lost = current.0.saturating_sub(self.reported.0),
            pool_exhausted = current.1.saturating_sub(self.reported.1),
            timing_lost = current.2.saturating_sub(self.reported.2),
            total_lost = stream.total_lost(),
            "samples lost in acquisition"
        );
        self.reported = current;
        self.last = Some(now);
    }
}

/// The settings re-applied after an open: the last ones, Bias-T off (the Bias-T policy applies
/// the operator's choice afterwards).
fn reapplied(settings: &DeviceSettings) -> DeviceSettings {
    DeviceSettings {
        bias_tee: false,
        ..settings.clone()
    }
}

impl Worker {
    fn run(mut self, opened: &SyncSender<Result<(), ConnectionError>>, done: &Done) {
        // The caller may have given up waiting: a failed send changes nothing, the state says
        // the rest. The state is final before the caller learns the result.
        match self.open_first() {
            Ok(()) => {
                let _ = opened.try_send(Ok(()));
                self.serve();
                self.finish();
            }
            Err(error) => {
                let reason = failure_reason(&error);
                if self.retries(&reason) {
                    // A remote source whose server does not answer: owned, `Reconnecting`, and
                    // retried by its policy; the caller learns why (ADR-034 decision 4).
                    self.inner
                        .devices
                        .set_reachability(&self.id, Some(reason.clone()));
                    self.start_reconnecting(reason.clone());
                    let _ = opened.try_send(Err(ConnectionError::ReconnectingAfter(reason)));
                    self.serve();
                    self.finish();
                } else {
                    if self.remote {
                        self.inner
                            .devices
                            .set_reachability(&self.id, Some(reason.clone()));
                    }
                    self.exit = Some(Exit::OpenFailed(reason));
                    self.finish();
                    let _ = opened.try_send(Err(error));
                }
            }
        }
        done.set();
    }

    /// Whether a failure of this device is retried: a remote source with reconnection on, a
    /// failure that is not final ([`crate::retry_of`]) and the application not stopping.
    fn retries(&self, reason: &StateReason) -> bool {
        self.remote
            && !self.probe
            && self.policy.enabled
            && retry_of_reason(reason) == Retry::Reconnect
            && !self.inner.closing.load(Ordering::Acquire)
    }

    /// Waits for the device: `Reconnecting` with `reason`, the first attempt after the initial
    /// interval.
    fn start_reconnecting(&mut self, reason: StateReason) {
        self.backoff = Some(Backoff::start_within(self.policy, self.now(), self.limit));
        lock(&self.shared.state).attempts = 0;
        self.sync_due();
        self.set(&DeviceState::with_reason(Lifecycle::Reconnecting, reason));
    }

    /// Publishes when the next reconnection attempt is due, for the status of the device.
    fn sync_due(&self) {
        lock(&self.shared.state).next_due = self.backoff.as_ref().map(Backoff::due);
    }

    /// The policy of a remote source as configured now: its name and policy apply at once to an
    /// owned source (ADR-034 decision 1).
    fn refresh_policy(&mut self) {
        if !self.remote {
            return;
        }
        if let Some(source) = self.inner.devices.remote_source(&self.id) {
            self.policy = source.policy;
            if let Some(backoff) = self.backoff.as_mut() {
                backoff.set_policy(source.policy, self.limit);
            }
        }
    }

    /// A state of the open device, with the warning it keeps while connected.
    fn state_of(&self, lifecycle: Lifecycle) -> DeviceState {
        match (&self.warning, lifecycle) {
            (Some(warning), Lifecycle::Connected | Lifecycle::Streaming) => {
                DeviceState::with_reason(lifecycle, warning.clone())
            }
            _ => DeviceState::new(lifecycle),
        }
    }

    /// The identity check of a remote source at each connection (ADR-034 decision 3). Returns
    /// whether the stored settings may be applied. A changed receiver that the settings suit is
    /// accepted with the warning `device.identity_changed`; one they do not suit is refused when
    /// the connection is automatic (`device.identity_incompatible`, retried; the stored identity
    /// is kept) and accepted with its defaults when the operator connects.
    fn check_identity(
        &mut self,
        device: &mut Box<dyn Device>,
        settings: Option<&DeviceSettings>,
        automatic: bool,
    ) -> Result<bool, ConnectionError> {
        if !self.remote || self.probe {
            return Ok(true);
        }
        let Some(store) = self.inner.store.clone() else {
            return Ok(true);
        };
        let current = RemoteIdentity::of(device.descriptor());
        let previous = match store.remote_identity(&self.id) {
            None => {
                store.save_remote_identity(&self.id, &current);
                return Ok(true);
            }
            Some(previous) if previous == current => return Ok(true),
            Some(previous) => previous,
        };
        let refusal = settings.and_then(|settings| {
            let settings = reapplied(settings);
            validate_settings(&device.capabilities_for(&settings), &settings).err()
        });
        if let Some(refusal) = &refusal
            && automatic
        {
            let _ = device.disconnect();
            return Err(ConnectionError::ReconnectingAfter(StateReason::new(
                IDENTITY_INCOMPATIBLE_CODE,
                format!(
                    "The server now serves another receiver ({current}) that refuses a stored \
                     setting: {refusal}"
                ),
            )));
        }
        store.save_remote_identity(&self.id, &current);
        sdr_log!(
            warn,
            device = self.id.as_str(),
            code = IDENTITY_CHANGED_CODE,
            previous = %previous,
            current = %current,
            "the remote source now serves another receiver"
        );
        if let Some(refusal) = &refusal {
            sdr_log!(
                warn,
                device = self.id.as_str(),
                code = refusal.code(),
                "the stored settings were not applied: {refusal}"
            );
        }
        self.warning = Some(StateReason::new(
            IDENTITY_CHANGED_CODE,
            format!("The server now serves another receiver: {current} (was {previous})."),
        ));
        self.inner.events.publish(ConnectionEvent::IdentityChanged {
            id: self.id.clone(),
            previous,
            current,
        });
        Ok(refusal.is_none())
    }

    fn now(&self) -> Duration {
        self.inner.clock.now()
    }

    fn set(&self, state: &DeviceState) {
        set_state(&self.inner, &self.id, &self.shared, state);
    }

    /// Where the worker really is.
    fn actual(&self) -> Lifecycle {
        match (&self.device, &self.stream, &self.backoff) {
            (Some(_), Some(_), _) => Lifecycle::Streaming,
            (Some(_), None, _) => Lifecycle::Connected,
            (None, _, Some(_)) => Lifecycle::Reconnecting,
            (None, _, None) => Lifecycle::Connecting,
        }
    }

    fn open(&self, entry: &DeviceEntry) -> Result<Box<dyn Device>, ConnectionError> {
        if entry.is_remote() {
            // The endpoint configured now: a change made since the device was owned is used at
            // its next connection (ADR-034 decision 1).
            let source = self
                .inner
                .devices
                .remote_source(&self.id)
                .ok_or(ConnectionError::NotListed)?;
            let connect = self.inner.devices.remote_connector(source.driver)?;
            return Ok(connect(&source.endpoint)?);
        }
        let connect = self
            .inner
            .devices
            .connector(entry.descriptor.driver)
            .ok_or(ConnectionError::Driver(SdrHalError::DriverUnavailable))?;
        Ok(connect(&entry.descriptor)?)
    }

    fn open_first(&mut self) -> Result<(), ConnectionError> {
        let automatic = self.automatic;
        self.open_initial(automatic)
    }

    /// The first open of the device (also when a remote source's first open is retried): the
    /// stored settings, then the Bias-T choice.
    fn open_initial(&mut self, automatic: bool) -> Result<(), ConnectionError> {
        let mut device = self.open(&self.entry.clone())?;
        let stored = self.stored_settings.clone();
        let apply = self.check_identity(&mut device, stored.as_ref(), automatic)?;
        self.inner.devices.set_usage(&self.id, Usage::Open);
        if self.remote {
            self.inner.devices.set_reachability(&self.id, None);
        }
        self.opened_once = true;
        let stored = self.stored_settings.take().filter(|_| apply);
        if let Some(settings) = stored {
            match device.configure(&reapplied(&settings)) {
                Ok(applied) => self.applied = Some(applied),
                Err(error) => sdr_log!(
                    warn,
                    device = self.id.as_str(),
                    code = error.code(),
                    "the stored settings were not applied: {error}"
                ),
            }
        }
        // Off unless the operator chose otherwise: never on by default.
        self.bias
            .apply_choice(&self.id, device.as_mut(), ChangeOrigin::Configuration);
        self.device = Some(device);
        self.refresh_bias();
        self.next_snapshot = self.now();
        self.set(&self.state_of(Lifecycle::Connected));
        self.settings_changed(false);
        self.capabilities_changed();
        Ok(())
    }

    fn serve(&mut self) {
        while self.exit.is_none() {
            if self.inner.closing.load(Ordering::Acquire) {
                self.exit = Some(Exit::Released(None));
                break;
            }
            let wait = self
                .next_deadline()
                .saturating_sub(self.now())
                .clamp(Duration::from_millis(1), self.inner.settings.poll_interval);
            match self.commands.recv_timeout(wait) {
                Ok(Command::Shutdown) | Err(RecvTimeoutError::Disconnected) => {
                    self.exit = Some(Exit::Released(None));
                }
                Ok(Command::Disconnect(reply)) => self.exit = Some(Exit::Released(Some(reply))),
                Ok(command) => {
                    self.handle(command);
                    self.settle();
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            if self.exit.is_none() {
                self.tick();
            }
        }
    }

    fn next_deadline(&self) -> Duration {
        match &self.backoff {
            Some(backoff) => backoff.due().min(self.next_snapshot),
            None => self.next_snapshot,
        }
    }

    /// After a command: a device reported `Error` because a call was late is back where the
    /// worker really is.
    fn settle(&self) {
        if self.exit.is_some() {
            return;
        }
        let current = lock(&self.shared.state).state.clone();
        if current.lifecycle == Lifecycle::Failed
            && current
                .reason
                .as_ref()
                .is_some_and(|r| r.code() == NOT_RESPONDING_CODE)
        {
            self.set(&self.state_of(self.actual()));
        }
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::Configure(settings, reply) => {
                let result = self.configure(&settings);
                self.reply_setting(&reply, result);
            }
            Command::SetFrequency(value, reply) => {
                let result = self.control(|d| d.set_frequency(value));
                self.reply_setting(&reply, result);
            }
            Command::SetSampleRate(value, reply) => {
                let result = self.control(|d| d.set_sample_rate(value));
                self.reply_setting(&reply, result);
            }
            Command::SetBandwidth(value, reply) => {
                let result = self.control(|d| d.set_bandwidth(value));
                self.reply_setting(&reply, result);
            }
            Command::SetGain(value, reply) => {
                let result = self.control(|d| d.set_gain(&value));
                self.reply_setting(&reply, result);
            }
            Command::SetAgc(value, reply) => {
                let result = self.control(|d| d.set_agc(&value));
                self.reply_setting(&reply, result);
            }
            Command::SetBiasTee(value, reply) => {
                let result = self.set_bias_tee(value);
                self.reply_setting(&reply, result);
            }
            Command::StartStream(consumer, reply) => {
                let result = self.start_stream(consumer);
                let _ = reply.try_send(result);
            }
            Command::StopStream(reply) => {
                self.stop_stream();
                let _ = reply.try_send(Ok(()));
            }
            Command::Capabilities(reply) => {
                let result = self.control(|d| Ok(d.capabilities().clone()));
                let _ = reply.try_send(result);
            }
            Command::Status(reply) => {
                let result = self.control(|d| Ok(d.status()));
                let _ = reply.try_send(result);
            }
            // A wake only leads to the checks of `tick`; Disconnect and Shutdown end `serve`.
            Command::Wake | Command::Disconnect(_) | Command::Shutdown => {}
        }
    }

    /// `Configure` under the Bias-T policy: a set that asks for the Bias-T on is an operator
    /// decision and is refused on a unit without one; the Bias-T the set leaves applied is the
    /// operator's choice from then on.
    fn configure(&mut self, settings: &DeviceSettings) -> Result<DeviceSettings, ConnectionError> {
        let refusal = self.device.as_deref().and_then(|d| {
            bias_tee::check_command(d.capabilities(), settings.bias_tee, false).err()
        });
        if let Some(refusal) = refusal {
            bias_tee::audit_refusal(&self.id, ChangeOrigin::Operator, settings.bias_tee, refusal);
            return Err(ConnectionError::BiasTee(refusal));
        }
        let before = self.bias_enabled();
        let applied = self.control(|d| d.configure(settings))?;
        if self
            .device
            .as_deref()
            .is_some_and(|d| d.capabilities().has_bias_tee())
        {
            let enabled = applied.bias_tee;
            // A configuration that leaves the Bias-T as it was is not a Bias-T change.
            self.bias_commanded(enabled, before != Some(enabled));
        }
        Ok(applied)
    }

    /// `SetBiasTee` under the Bias-T policy: checked against the capability and the connection
    /// before the driver is called; on success the operator's choice follows the command.
    fn set_bias_tee(&mut self, enabled: bool) -> Result<bool, ConnectionError> {
        let refusal = match self.device.as_deref() {
            None => Some(BiasTeeRefusal::Unknown),
            Some(device) => bias_tee::check_command(device.capabilities(), enabled, true).err(),
        };
        if let Some(refusal) = refusal {
            bias_tee::audit_refusal(&self.id, ChangeOrigin::Operator, enabled, refusal);
            return Err(ConnectionError::BiasTee(refusal));
        }
        let applied = self.control(|d| d.set_bias_tee(enabled))?;
        self.bias_commanded(applied, true);
        Ok(applied)
    }

    /// Whether the open device reports its Bias-T on; `None` without a Bias-T or a report.
    fn bias_enabled(&self) -> Option<bool> {
        self.device
            .as_deref()
            .and_then(|d| d.status().bias_tee)
            .map(|state| state.enabled)
    }

    /// After a command of the operator left the Bias-T as `enabled`: audits it (`audit`), keeps
    /// the choice and stores it when it changed. Runs before the caller gets its reply, so that
    /// the state the caller reads next is the new one.
    fn bias_commanded(&mut self, enabled: bool, audit: bool) {
        if audit && let Some(device) = self.device.as_deref() {
            bias_tee::audit(&self.id, ChangeOrigin::Operator, enabled, device);
        }
        if self.bias.choose(enabled)
            && let Some(store) = &self.inner.store
        {
            store.save_bias_tee(&self.id, enabled);
        }
        self.refresh_bias();
    }

    /// Updates the Bias-T status the manager reports: that of the open device, or unknown
    /// while the device is not open.
    fn refresh_bias(&self) {
        let status = match self.device.as_deref() {
            Some(device) => BiasTeeStatus::of_open(
                device.capabilities(),
                device.status().bias_tee,
                self.bias.choice(),
            ),
            None => BiasTeeStatus::unknown(self.bias.choice()),
        };
        lock(&self.shared.state).bias_tee = status;
    }

    /// Runs a control call on the open device. A `Disconnected` error starts the loss handling.
    fn control<T>(
        &mut self,
        call: impl FnOnce(&mut dyn Device) -> Result<T, SdrHalError>,
    ) -> Result<T, ConnectionError> {
        let Some(device) = self.device.as_deref_mut() else {
            return Err(ConnectionError::Reconnecting);
        };
        match call(device) {
            Ok(value) => Ok(value),
            Err(SdrHalError::Disconnected) => {
                self.lost(reason_of(&SdrHalError::Disconnected));
                Err(ConnectionError::Driver(SdrHalError::Disconnected))
            }
            // A remote source whose server went silent is lost like a unit unplugged.
            Err(SdrHalError::StreamSilent) if self.remote => {
                self.lost(reason_of(&SdrHalError::StreamSilent));
                Err(ConnectionError::Driver(SdrHalError::StreamSilent))
            }
            Err(error) => Err(ConnectionError::Driver(error)),
        }
    }

    /// Replies to a setting command; on success, records and publishes the settings applied.
    fn reply_setting<T>(&mut self, reply: &Reply<T>, result: Result<T, ConnectionError>) {
        // The state and the events come first: a caller that gets the reply reads the settings
        // and the events of its own command, however late this thread runs.
        if result.is_ok() {
            self.applied = self.device.as_ref().and_then(|d| d.status().applied);
            self.settings_changed(true);
            self.capabilities_changed();
        }
        let _ = reply.try_send(result);
    }

    /// Records the capabilities of the open device and publishes them when their revision or
    /// content changed since they were last seen (a setting changed them, or the unit reopened
    /// after a loss reports others). The first capabilities of a connection are recorded, not
    /// published: `capabilities` reads them.
    fn capabilities_changed(&mut self) {
        let Some(device) = &self.device else {
            return;
        };
        let current = device.capabilities();
        if self.capabilities.as_deref() == Some(current) {
            return;
        }
        let current = Arc::new(current.clone());
        lock(&self.inner.cache).insert(
            self.id.clone(),
            CachedCapabilities {
                capabilities: Arc::clone(&current),
                observed_at: SystemTime::now(),
                identity: self.remote.then(|| RemoteIdentity::of(device.descriptor())),
            },
        );
        let previous = self.capabilities.replace(Arc::clone(&current));
        if previous.is_some() && !self.probe {
            self.inner
                .events
                .publish(ConnectionEvent::CapabilitiesChanged {
                    id: self.id.clone(),
                    capabilities: current,
                });
        }
    }

    /// A remote server whose settings changed outside the station's commands (a `SpyServer`
    /// controlled by another client, or the hand-over of its control, ADR-034 decision 5):
    /// records and publishes the settings its driver reports, without storing them as the
    /// operator's.
    fn follow_remote_settings(&mut self, status: &DeviceStatus) {
        if !self.remote || status.applied.is_none() || status.applied == self.applied {
            return;
        }
        self.applied.clone_from(&status.applied);
        self.settings_changed(false);
    }

    /// Publishes the settings applied and, when `persist`, stores them.
    fn settings_changed(&self, persist: bool) {
        let Some(applied) = &self.applied else {
            return;
        };
        lock(&self.shared.state).settings = Some(applied.clone());
        self.shared
            .acquisition
            .tune
            .set(applied.frequency.0, applied.sample_rate.0);
        self.inner.events.publish(ConnectionEvent::SettingsChanged {
            id: self.id.clone(),
            settings: Arc::new(applied.clone()),
        });
        if persist && let Some(store) = &self.inner.store {
            store.save_settings(&self.id, &reapplied(applied));
        }
    }

    fn start_stream(&mut self, consumer: Consumer) -> Result<Option<StreamLease>, ConnectionError> {
        if self.stream.is_some() {
            return Err(ConnectionError::StreamBusy);
        }
        let reader = self.control(|d| d.start_stream())?;
        let waker = self.waker.clone();
        let lease_shared = LeaseShared::new(
            reader,
            Box::new(move || {
                let _ = waker.try_send(Command::Wake);
            }),
        );
        let lease = StreamLease::new(self.id.clone(), Arc::clone(&lease_shared));
        let (acquisition, handed) = match consumer {
            Consumer::Lease => (None, Some(lease)),
            Consumer::Acquisition => {
                match acquisition::spawn(
                    &self.inner.threads,
                    format!("swr-acq-{}", self.generation),
                    lease,
                    &self.shared.acquisition,
                    self.inner.settings.acquisition,
                ) {
                    Ok(thread) => (Some(thread), None),
                    Err(error) => {
                        lease_shared.end();
                        if let Some(device) = self.device.as_mut() {
                            let _ = device.stop_stream();
                        }
                        sdr_log!(error, device = self.id.as_str(), %error, "cannot start the acquisition thread");
                        return Err(ConnectionError::Driver(SdrHalError::LibraryError {
                            operation: Operation::StartStream,
                            code: "thread_spawn",
                            context: error.to_string(),
                        }));
                    }
                }
            }
        };
        self.stream = Some(ActiveStream {
            lease: lease_shared,
            acquisition,
        });
        self.inner.devices.set_usage(&self.id, Usage::Streaming);
        self.set(&self.state_of(Lifecycle::Streaming));
        Ok(handed)
    }

    /// Stops the stream for good: the lease ends first, so its holder sees the end as final.
    fn stop_stream(&mut self) {
        let Some(stream) = self.stream.take() else {
            return;
        };
        stream.lease.end();
        if let Some(device) = self.device.as_mut() {
            if let Err(error) = device.stop_stream() {
                sdr_log!(
                    warn,
                    device = self.id.as_str(),
                    code = error.code(),
                    "stop stream: {error}"
                );
            }
            self.inner.devices.set_usage(&self.id, Usage::Open);
        }
        if let Some(thread) = stream.acquisition {
            self.join_acquisition(&thread);
        }
        if self.device.is_some() {
            self.set(&self.state_of(Lifecycle::Connected));
        }
    }

    /// Waits for the acquisition thread of a stream that was ended. A thread still blocked in the
    /// driver is logged and left: it ends at its next read.
    fn join_acquisition(&self, thread: &AcquisitionThread) {
        thread.stop();
        let timeout = self.inner.settings.acquisition.read_timeout + ACQUISITION_JOIN_MARGIN;
        if !thread.join(timeout) {
            sdr_log!(
                warn,
                device = self.id.as_str(),
                "the acquisition thread did not stop in time"
            );
        }
    }

    fn tick(&mut self) {
        let now = self.now();
        let mut lost: Option<StateReason> = None;
        let (released, cause) = match &self.stream {
            Some(stream) if stream.lease.is_released() => (true, stream.lease.take_cause()),
            Some(stream) if self.device.is_some() => (false, stream.lease.take_cause()),
            _ => (false, None),
        };
        if cause == Some(StreamError::EndOfStream) {
            // A file played to its end: the stream stops, the device stays connected.
            self.stop_stream();
            sdr_log!(
                info,
                device = self.id.as_str(),
                "the source has no more samples: the stream stopped"
            );
            self.inner.events.publish(ConnectionEvent::StreamEnded {
                id: self.id.clone(),
            });
        } else if released {
            self.stop_stream();
        } else if let Some(cause) = cause {
            lost = Some(self.stream_end_reason(cause));
        }
        if lost.is_none()
            && self.device.is_some()
            && self.inner.devices.missing_scans(&self.id) >= MISSING_SCANS_FOR_LOSS
        {
            lost = Some(StateReason::new(
                ABSENT_CODE,
                "The SDR device is no longer reported by its driver.",
            ));
        }
        if let Some(reason) = lost {
            self.lost(reason);
        }
        if now >= self.next_snapshot {
            self.next_snapshot = now.saturating_add(self.inner.settings.status_interval);
            let status = self.device.as_ref().map(|d| d.status());
            if let Some(status) = &status
                && status.connection == ConnectionState::Lost
            {
                self.lost(reason_of(
                    status
                        .last_error
                        .as_ref()
                        .unwrap_or(&SdrHalError::Disconnected),
                ));
            }
            let status = if self.device.is_some() { status } else { None };
            if let Some(status) = &status {
                self.follow_remote_settings(status);
            }
            self.refresh_bias();
            self.publish_snapshot(now, status);
        }
        if self.exit.is_none() && self.backoff.is_some_and(|b| b.is_due(now)) {
            self.attempt(now);
        }
    }

    /// Why the reader ended without being stopped: from the driver's status when it knows.
    fn stream_end_reason(&self, cause: StreamError) -> StateReason {
        let status = self.device.as_ref().map(|d| d.status());
        match (cause, status) {
            (_, Some(status)) if status.connection == ConnectionState::Lost => reason_of(
                status
                    .last_error
                    .as_ref()
                    .unwrap_or(&SdrHalError::Disconnected),
            ),
            (StreamError::Disconnected, _) => reason_of(&SdrHalError::Disconnected),
            (
                _,
                Some(DeviceStatus {
                    last_error: Some(error),
                    ..
                }),
            ) => reason_of(&error),
            _ => StateReason::new(
                crate::error::STREAM_FAILED_CODE,
                "The stream of the SDR device ended unexpectedly.",
            ),
        }
    }

    /// The device was lost: release it, keep the lease for a resumption, and reconnect when the
    /// policy says so.
    fn lost(&mut self, reason: StateReason) {
        if let Some(mut device) = self.device.take() {
            // Releasing a lost unit may fail; it is released anyway.
            let _ = device.disconnect();
        }
        if let Some(stream) = &self.stream {
            let _ = stream.lease.take_cause();
        }
        self.inner.devices.set_usage(&self.id, Usage::Closed);
        // The unit cannot be reached: its Bias-T state is unknown until it is connected again.
        self.refresh_bias();
        let _ = self.inner.devices.request_rescan();
        self.refresh_policy();
        if self.remote && retry_of_reason(&reason) == Retry::Final {
            // Another protocol on the port, an unsupported version: the operator decides.
            self.exit = Some(Exit::OpenFailed(reason));
        } else if self.policy.enabled {
            self.start_reconnecting(reason);
        } else {
            self.exit = Some(Exit::Lost(reason));
        }
    }

    /// One reconnection attempt.
    fn attempt(&mut self, now: Duration) {
        let Some(mut backoff) = self.backoff else {
            return;
        };
        let attempt = backoff.attempted();
        lock(&self.shared.state).attempts = attempt;
        if self.remote {
            self.attempt_remote(now, backoff, attempt);
            return;
        }
        let failure = match reconnect::find(&self.entry, &self.inner.devices.list()) {
            Candidate::Absent => Some(StateReason::new(
                ABSENT_CODE,
                "The SDR device is not present.",
            )),
            Candidate::Ambiguous => Some(StateReason::new(
                AMBIGUOUS_CODE,
                "A device is present but it cannot be told apart from another one.",
            )),
            Candidate::Found(entry) => {
                let result = self.reopen(*entry);
                self.capabilities_changed();
                result.err().map(|e| match e {
                    ConnectionError::Driver(error) => reason_of(&error),
                    other => StateReason::new(other.code(), other.to_string()),
                })
            }
        };
        match failure {
            None => {
                self.backoff = None;
                self.sync_due();
                self.inner
                    .events
                    .publish(ConnectionEvent::ReconnectAttempt {
                        id: self.id.clone(),
                        attempt,
                        failure: None,
                        next_in: None,
                    });
                self.refresh_bias();
                self.set(&self.state_of(self.actual()));
                self.settings_changed(false);
            }
            Some(reason) => {
                let next = backoff.failed(now);
                self.backoff = Some(backoff);
                self.sync_due();
                if attempt == 1 || attempt.is_power_of_two() {
                    sdr_log!(
                        info,
                        device = self.id.as_str(),
                        attempt,
                        code = reason.code(),
                        next_in_ms = u64::try_from(next.as_millis()).unwrap_or(u64::MAX),
                        "reconnection attempt failed"
                    );
                }
                self.inner
                    .events
                    .publish(ConnectionEvent::ReconnectAttempt {
                        id: self.id.clone(),
                        attempt,
                        failure: Some(reason),
                        next_in: Some(next),
                    });
                let _ = self.inner.devices.request_rescan();
            }
        }
    }

    /// One attempt of a remote source: its server at the endpoint configured now. A first open
    /// that never succeeded runs as the first open (stored settings); a later one as a reopen. An
    /// attempt that fails with a final failure leaves the device `Failed`.
    fn attempt_remote(&mut self, now: Duration, mut backoff: Backoff, attempt: u32) {
        let reopened = self.opened_once;
        let result = if reopened {
            let entry = self.entry.clone();
            let result = self.reopen(entry);
            self.capabilities_changed();
            result
        } else {
            self.open_initial(true)
        };
        let failure = result.err().map(|error| failure_reason(&error));
        self.inner
            .devices
            .set_reachability(&self.id, failure.clone());
        let Some(reason) = failure else {
            self.backoff = None;
            self.sync_due();
            // The Bias-T is read back before the reconnection is announced, so that whoever
            // receives the announcement finds the current state.
            self.refresh_bias();
            self.inner
                .events
                .publish(ConnectionEvent::ReconnectAttempt {
                    id: self.id.clone(),
                    attempt,
                    failure: None,
                    next_in: None,
                });
            self.set(&self.state_of(self.actual()));
            // A first open published its settings already.
            if reopened {
                self.settings_changed(false);
            }
            return;
        };
        if retry_of_reason(&reason) == Retry::Final {
            self.inner
                .events
                .publish(ConnectionEvent::ReconnectAttempt {
                    id: self.id.clone(),
                    attempt,
                    failure: Some(reason.clone()),
                    next_in: None,
                });
            self.exit = Some(Exit::OpenFailed(reason));
            return;
        }
        self.refresh_policy_of(&mut backoff);
        let next = backoff.failed(now);
        self.backoff = Some(backoff);
        self.sync_due();
        if attempt == 1 || attempt.is_power_of_two() {
            sdr_log!(
                info,
                device = self.id.as_str(),
                attempt,
                code = reason.code(),
                next_in_ms = u64::try_from(next.as_millis()).unwrap_or(u64::MAX),
                "reconnection attempt failed"
            );
        }
        // The reason of the state follows the last failure.
        self.set_reason(&reason);
        self.inner
            .events
            .publish(ConnectionEvent::ReconnectAttempt {
                id: self.id.clone(),
                attempt,
                failure: Some(reason),
                next_in: Some(next),
            });
    }

    /// [`Self::refresh_policy`] for a backoff taken out of the worker during an attempt.
    fn refresh_policy_of(&mut self, backoff: &mut Backoff) {
        if let Some(source) = self.inner.devices.remote_source(&self.id) {
            self.policy = source.policy;
            backoff.set_policy(source.policy, self.limit);
        }
    }

    /// Replaces the reason of the `Reconnecting` state without a transition.
    fn set_reason(&self, reason: &StateReason) {
        let mut current = lock(&self.shared.state);
        if current.state.lifecycle == Lifecycle::Reconnecting {
            current.state.reason = Some(reason.clone());
        }
    }

    /// Opens the device again, re-applies the last settings and the operator's Bias-T choice (off
    /// unless chosen otherwise), and resumes the stream when it was running. The Bias-T is applied
    /// before the stream starts, as a unit may refuse the change while streaming.
    fn reopen(&mut self, entry: DeviceEntry) -> Result<(), ConnectionError> {
        let mut device = self.open(&entry)?;
        // A reconnection is automatic: an incompatible receiver is refused and retried.
        let applied = self.applied.clone();
        let apply = self.check_identity(&mut device, applied.as_ref(), true)?;
        if let Some(settings) = applied.filter(|_| apply) {
            self.applied = Some(device.configure(&reapplied(&settings))?);
        }
        self.bias
            .apply_choice(&self.id, device.as_mut(), ChangeOrigin::Reconnect);
        if let Some(stream) = &self.stream {
            let reader = device.start_stream()?;
            stream.lease.resume(reader);
            self.inner.devices.set_usage(&self.id, Usage::Streaming);
        } else {
            self.inner.devices.set_usage(&self.id, Usage::Open);
        }
        self.entry = entry;
        self.device = Some(device);
        // The Bias-T status is current before anything announces the reconnection: the attempt
        // event and the state change are published after `reopen` returns, and a reader that acts
        // on either must not still find the status of the lost device (unknown).
        self.refresh_bias();
        Ok(())
    }

    fn publish_snapshot(&mut self, now: Duration, device: Option<DeviceStatus>) {
        let mut stream = self.shared.acquisition.counters.stats();
        if let Some((at, samples)) = self.last_rate {
            let elapsed = now.saturating_sub(at).as_secs_f64();
            if elapsed > 0.0 {
                #[allow(clippy::cast_precision_loss)] // a rate, not a count
                let delta = stream.samples.saturating_sub(samples) as f64;
                stream.throughput = Some(delta / elapsed);
            }
        }
        self.last_rate = Some((now, stream.samples));
        let interval = self.inner.settings.acquisition.loss_log_interval;
        self.losses.report(&self.id, &stream, now, interval);
        self.assess(now);
        let snapshot = {
            let mut shared = lock(&self.shared.state);
            let snapshot = Arc::new(StatusSnapshot {
                id: self.id.clone(),
                state: shared.state.clone(),
                settings: self.applied.clone(),
                stream,
                device,
                bias_tee: shared.bias_tee.clone(),
                reconnect_attempts: shared.attempts,
                at: now,
            });
            shared.snapshot = Some(Arc::clone(&snapshot));
            snapshot
        };
        self.inner.snapshots.publish(snapshot);
    }

    /// The backpressure assessment (task 059), off the acquisition thread: each subscriber's
    /// overload window takes the counters of its queue, the taps' strides follow the level, the
    /// processing load goes to the load signal, and a consumer of reception data that starts or
    /// stops dropping is logged once.
    fn assess(&mut self, now: Duration) {
        let level: Option<DegradationLevel> = lock(&self.inner.load)
            .degradation
            .as_ref()
            .map(DegradationState::current);
        let assessment = self.shared.acquisition.hub.assess(now, level);
        lock(&self.inner.load).set(self.generation, assessment.processing_load);
        if assessment.lossless_dropping != self.dropping {
            self.dropping = assessment.lossless_dropping;
            if self.dropping {
                acquisition_log!(
                    warn,
                    device = self.id.as_str(),
                    code = crate::error::CONSUMER_OVERLOADED_CODE,
                    load = assessment.processing_load,
                    "a consumer of the samples cannot keep up: received blocks are dropped"
                );
            } else {
                acquisition_log!(
                    info,
                    device = self.id.as_str(),
                    "every consumer of the samples keeps up again"
                );
            }
        }
    }

    /// Releases everything and leaves the device in its final state.
    fn finish(&mut self) {
        lock(&self.inner.load).set(self.generation, None);
        if let Some(stream) = self.stream.take() {
            stream.lease.end();
            if let Some(device) = self.device.as_mut() {
                let _ = device.stop_stream();
            }
            if let Some(thread) = stream.acquisition {
                self.join_acquisition(&thread);
            }
        }
        // The device is released: its subscribers see the end of their queue.
        self.shared.acquisition.hub.close();
        if let Some(mut device) = self.device.take() {
            // The stream is stopped: the Bias-T goes off before the unit is released, on an
            // orderly release and on shutdown alike.
            bias_tee::release(&self.id, device.as_mut());
            if let Err(error) = device.disconnect() {
                sdr_log!(
                    warn,
                    device = self.id.as_str(),
                    code = error.code(),
                    "disconnect: {error}"
                );
            }
        }
        self.inner.devices.set_usage(&self.id, Usage::Closed);
        let (state, reply) = match self.exit.take() {
            Some(Exit::Lost(reason)) => (DeviceState::with_reason(Lifecycle::Lost, reason), None),
            Some(Exit::OpenFailed(reason)) => {
                (DeviceState::with_reason(Lifecycle::Failed, reason), None)
            }
            Some(Exit::Released(reply)) => (DeviceState::new(Lifecycle::Detected), reply),
            None => (DeviceState::new(Lifecycle::Detected), None),
        };
        {
            let mut table = lock(&self.inner.table);
            let mine = table.get(&self.id).is_some_and(|slot| {
                slot.worker
                    .as_ref()
                    .is_some_and(|w| w.generation == self.generation)
            });
            if mine {
                let detected = state.lifecycle == Lifecycle::Detected;
                if let Some(slot) = table.get_mut(&self.id) {
                    slot.worker = None;
                }
                self.set(&state);
                // A released device is known from the list again.
                if detected {
                    table.remove(&self.id);
                }
            }
        }
        if let Some(reply) = reply {
            let _ = reply.try_send(Ok(()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_kept_inside_their_limits() {
        let settings = ConnectionSettings {
            max_connected: 0,
            command_queue: 0,
            status_interval: Duration::ZERO,
            poll_interval: Duration::ZERO,
            ..ConnectionSettings::default()
        }
        .bounded();
        assert_eq!(settings.max_connected, 1);
        assert_eq!(settings.command_queue, 1);
        assert_eq!(settings.status_interval, MIN_STATUS_INTERVAL);
        assert!(settings.poll_interval > Duration::ZERO);
    }

    #[test]
    fn the_limit_comes_from_the_section() {
        let mut sdr = Sdr::default();
        assert_eq!(ConnectionSettings::from_config(&sdr).max_connected, 1);
        sdr.max_connected_devices = 3;
        assert_eq!(ConnectionSettings::from_config(&sdr).max_connected, 3);
    }

    #[test]
    fn reapplied_settings_never_switch_the_bias_tee_on() {
        let settings = DeviceSettings {
            frequency: Hertz(100_000_000),
            sample_rate: SamplesPerSecond(1_000_000),
            bandwidth: None,
            gain: GainMode::Stages(Vec::new()),
            agc: AgcSetting::Off,
            bias_tee: true,
            format: swr_core::SampleFormat::Cu8,
            device_settings: Vec::new(),
        };
        assert!(!reapplied(&settings).bias_tee);
    }
}
