// SPDX-License-Identifier: GPL-3.0-or-later

//! Discovery: one device list for every enabled driver, refreshed by scans that never overlap,
//! replaced atomically so that readers never wait for a scan.
//!
//! A scan asks every driver that can be enumerated for its units (each on its own enumeration
//! worker, bounded by the scan time limit), identifies them, merges the units an alternative
//! driver also reports, keeps the devices the manager has open from its own state, and publishes
//! one event per change. Rules: `docs/modules/swr-device.md#discovery`.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use swr_config::{MAX_SCAN_INTERVAL_SECONDS, MIN_SCAN_INTERVAL_SECONDS, Sdr};
use swr_core::{EventBus, StandardState, StateReason};
use swr_sdr_hal::{DeviceDescriptor, DriverId, SdrHalError};

use crate::events::DeviceEvent;
use crate::identity::{DeviceEntry, DeviceId, RemoteListing, identify, merge_alternatives};
use crate::remote::{RemoteSource, RemoteSourceProvider};
use crate::source::{
    ConnectFn, ConnectRemoteFn, DiscoveryResult, DriverSource, Worker, WorkerReply,
};

/// Time limit of one scan when none is configured.
pub const DEFAULT_SCAN_TIMEOUT: Duration = Duration::from_secs(10);
/// Most units kept from one driver in one scan; the rest are ignored and logged.
pub const MAX_DEVICES_PER_DRIVER: usize = 64;
/// Code of the state of a driver whose enumeration exceeded the scan time limit.
pub const DISCOVERY_TIMEOUT_CODE: &str = "device.discovery_timeout";

macro_rules! sdr_log {
    ($level:ident, $($arg:tt)+) => {
        ::tracing::$level!(category = "SDR", $($arg)+)
    };
}

/// How discovery runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscoverySettings {
    /// Interval between two automatic scans.
    pub scan_interval: Duration,
    /// Whether the units of the simulated driver are listed.
    pub simulated_devices_enabled: bool,
    /// Time limit of one scan; a driver that has not answered by then is abandoned for this scan.
    pub scan_timeout: Duration,
}

impl DiscoverySettings {
    /// Settings from the `sdr` section. The interval is brought inside its limits (the
    /// configuration validation refuses values outside them already).
    #[must_use]
    pub fn from_config(sdr: &Sdr) -> Self {
        let seconds = sdr
            .scan_interval_seconds
            .clamp(MIN_SCAN_INTERVAL_SECONDS, MAX_SCAN_INTERVAL_SECONDS);
        Self {
            scan_interval: Duration::from_secs(seconds),
            simulated_devices_enabled: sdr.simulated_devices_enabled,
            scan_timeout: DEFAULT_SCAN_TIMEOUT,
        }
    }
}

impl Default for DiscoverySettings {
    fn default() -> Self {
        Self::from_config(&Sdr::default())
    }
}

/// How a device is used by the manager. Set by connection management (task 038).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Usage {
    /// Not open.
    Closed,
    /// Open, not streaming.
    Open,
    /// Open and streaming.
    Streaming,
}

/// State of one driver in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriverStatus {
    /// The driver.
    pub id: DriverId,
    /// `Unsupported` (not compiled), `Not Implemented` (no entry point), `Stopped` (simulated
    /// units disabled), `Available` (last enumeration succeeded), `Warning` (devices present but
    /// not accessible, or the enumeration exceeded the time limit) or `Error` (the enumeration
    /// failed), with the reason.
    pub state: StandardState,
    /// Devices of this driver in the list.
    pub devices: usize,
    /// Whether the last scan skipped the driver because one of its units streams and its
    /// enumeration is not safe while streaming. Its devices are kept as last seen.
    pub scan_postponed: bool,
}

/// The device list: a snapshot, replaced as a whole after each scan that changed something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceList {
    /// Incremented each time the list or a driver state changes.
    pub revision: u64,
    /// End of the last scan; `None` before the first one.
    pub last_scan: Option<SystemTime>,
    /// Devices, ordered by driver (registry order) and identifier.
    pub devices: Vec<Arc<DeviceEntry>>,
    /// Every driver, compiled or not, in registry order.
    pub drivers: Vec<DriverStatus>,
}

impl DeviceList {
    /// The device with this identifier.
    #[must_use]
    pub fn device(&self, id: &DeviceId) -> Option<&Arc<DeviceEntry>> {
        self.devices.iter().find(|d| &d.id == id)
    }

    /// The state of this driver.
    #[must_use]
    pub fn driver(&self, id: DriverId) -> Option<&DriverStatus> {
        self.drivers.iter().find(|d| d.id == id)
    }
}

/// What one scan changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScanReport {
    /// Revision of the list after the scan.
    pub revision: u64,
    /// Devices added.
    pub added: usize,
    /// Devices removed.
    pub removed: usize,
    /// Devices changed.
    pub changed: usize,
}

/// Command to the discovery thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Rescan,
    Stop,
}

/// The Device Manager: the device list and its discovery. Cloning shares the same manager.
#[derive(Clone)]
pub struct DeviceManager {
    inner: Arc<Inner>,
}

struct Inner {
    settings: DiscoverySettings,
    list: Mutex<Arc<DeviceList>>,
    scanner: Mutex<Scanner>,
    usage: Mutex<HashMap<DeviceId, Usage>>,
    /// Open devices that the last successful enumerations of their driver did not report, with
    /// the number of such enumerations in a row.
    missing: Mutex<HashMap<DeviceId, u32>>,
    events: EventBus<DeviceEvent>,
    commands: Mutex<Option<SyncSender<Command>>>,
    connectors: HashMap<DriverId, ConnectFn>,
    /// Remote Connect of the drivers that open remote sources.
    remote_connectors: HashMap<DriverId, ConnectRemoteFn>,
    /// Registry state of each driver, for the remote sources of a driver that cannot open them.
    driver_states: HashMap<DriverId, StandardState>,
    /// The configured remote sources and their reachability.
    remote: Mutex<RemoteState>,
}

/// The remote sources as discovery knows them.
#[derive(Debug, Default)]
struct RemoteState {
    provider: Option<Arc<dyn RemoteSourceProvider>>,
    /// Why the last attempt of each source failed, by device; absent after one that answered.
    unreachable: HashMap<DeviceId, StateReason>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl DeviceManager {
    /// A manager over `sources` (normally [`DriverSource::registry`]). Nothing is enumerated until
    /// the first scan; the list starts empty with every driver in its registry state.
    #[must_use]
    pub fn new(
        sources: Vec<DriverSource>,
        settings: DiscoverySettings,
        events: EventBus<DeviceEvent>,
    ) -> Self {
        let connectors = sources
            .iter()
            .filter_map(|source| Some((source.id(), source.connector()?)))
            .collect();
        let remote_connectors = sources
            .iter()
            .filter_map(|source| Some((source.id(), source.remote_connector()?)))
            .collect();
        let driver_states = sources
            .iter()
            .map(|source| (source.id(), source.registry_state().clone()))
            .collect();
        let scanner = Scanner::new(sources, settings);
        let list = DeviceList {
            revision: 0,
            last_scan: None,
            devices: Vec::new(),
            drivers: scanner.statuses(),
        };
        Self {
            inner: Arc::new(Inner {
                settings,
                list: Mutex::new(Arc::new(list)),
                scanner: Mutex::new(scanner),
                usage: Mutex::new(HashMap::new()),
                missing: Mutex::new(HashMap::new()),
                events,
                commands: Mutex::new(None),
                connectors,
                remote_connectors,
                driver_states,
                remote: Mutex::new(RemoteState::default()),
            }),
        }
    }

    /// A manager over every driver of the registry.
    #[must_use]
    pub fn with_registry(settings: DiscoverySettings, events: EventBus<DeviceEvent>) -> Self {
        Self::new(DriverSource::registry(), settings, events)
    }

    /// Where the configured remote sources are read (task 280): at each scan, which lists every
    /// source whether its host answers or not, and at each connection of a source. Requests a
    /// scan, so that the sources are listed at once when the discovery thread runs.
    pub fn set_remote_sources(&self, provider: Arc<dyn RemoteSourceProvider>) {
        lock(&self.inner.remote).provider = Some(provider);
        let _ = self.request_rescan();
    }

    /// The remote sources configured now.
    #[must_use]
    pub fn remote_sources(&self) -> Vec<RemoteSource> {
        let provider = lock(&self.inner.remote).provider.clone();
        provider.map(|p| p.remote_sources()).unwrap_or_default()
    }

    /// The configured remote source of a device, as configured now.
    #[must_use]
    pub fn remote_source(&self, id: &DeviceId) -> Option<RemoteSource> {
        self.remote_sources()
            .into_iter()
            .find(|source| &source.device_id() == id)
    }

    /// Records the result of the last attempt of a remote source: `None` when it answered. A
    /// change is listed at the next scan, which is requested.
    pub(crate) fn set_reachability(&self, id: &DeviceId, failure: Option<StateReason>) {
        let changed = {
            let mut remote = lock(&self.inner.remote);
            match failure {
                Some(reason) => {
                    remote.unreachable.insert(id.clone(), reason.clone()) != Some(reason)
                }
                None => remote.unreachable.remove(id).is_some(),
            }
        };
        if changed {
            let _ = self.request_rescan();
        }
    }

    /// Remote Connect of a driver, or why the driver cannot open a remote source: not compiled
    /// (`sdr.driver_not_compiled`) or without a remote entry point
    /// (`sdr.driver_not_implemented`).
    pub(crate) fn remote_connector(
        &self,
        driver: DriverId,
    ) -> Result<ConnectRemoteFn, SdrHalError> {
        if let Some(connect) = self.inner.remote_connectors.get(&driver) {
            return Ok(Arc::clone(connect));
        }
        Err(match self.inner.driver_states.get(&driver) {
            Some(StandardState::Unsupported) => SdrHalError::DriverNotCompiled,
            _ => SdrHalError::DriverNotImplemented,
        })
    }

    /// The list entries of the configured remote sources, built without I/O.
    fn remote_entries(&self) -> Vec<DeviceEntry> {
        let sources = self.remote_sources();
        let remote = lock(&self.inner.remote);
        let mut entries: Vec<DeviceEntry> = Vec::with_capacity(sources.len());
        for source in sources {
            let id = source.device_id();
            if entries.iter().any(|e| e.id == id) {
                continue;
            }
            let driver_state = if self.inner.remote_connectors.contains_key(&source.driver) {
                StandardState::Available
            } else {
                match self.inner.driver_states.get(&source.driver) {
                    Some(StandardState::Unsupported) => StandardState::Unsupported,
                    _ => StandardState::NotImplemented,
                }
            };
            entries.push(DeviceEntry {
                descriptor: source.descriptor(),
                stable_identifier: true,
                alternative_drivers: Vec::new(),
                remote: Some(RemoteListing {
                    source_id: source.source_id.clone(),
                    name: source.name.clone(),
                    driver_state,
                    unreachable: remote.unreachable.get(&id).cloned(),
                }),
                id,
            });
        }
        entries
    }

    /// The current list. Never waits for a scan.
    #[must_use]
    pub fn list(&self) -> Arc<DeviceList> {
        Arc::clone(&lock(&self.inner.list))
    }

    /// The settings the manager runs with.
    #[must_use]
    pub fn settings(&self) -> DiscoverySettings {
        self.inner.settings
    }

    /// The bus the manager publishes device events on.
    #[must_use]
    pub fn events(&self) -> &EventBus<DeviceEvent> {
        &self.inner.events
    }

    /// Records how the manager uses a device. A device that is open or streaming stays in the list
    /// from the manager's own state, whatever its driver reports; while one streams, the drivers
    /// whose enumeration is not safe while streaming are not scanned.
    pub fn set_usage(&self, id: &DeviceId, usage: Usage) {
        let mut map = lock(&self.inner.usage);
        let previous = if usage == Usage::Closed {
            map.remove(id)
        } else {
            map.insert(id.clone(), usage)
        };
        if previous.is_none() || usage == Usage::Closed {
            lock(&self.inner.missing).remove(id);
        }
    }

    /// For an open device: how many successful enumerations of its driver in a row did not report
    /// it (0 when the last one did, or when none ran since it was opened). Connection management
    /// treats a device missing from two of them as lost.
    #[must_use]
    pub fn missing_scans(&self, id: &DeviceId) -> u32 {
        lock(&self.inner.missing).get(id).copied().unwrap_or(0)
    }

    /// Scans now on the calling thread, after any scan in progress (scans never overlap), and
    /// publishes the changes. Blocks for at most the scan time limit.
    #[allow(clippy::must_use_candidate)] // scanning is the purpose; the report is informative
    pub fn scan_now(&self) -> ScanReport {
        let mut scanner = lock(&self.inner.scanner);
        let usage = lock(&self.inner.usage).clone();
        let previous = self.list();
        let remote = self.remote_entries();
        let outcome = scanner.scan(&previous, &usage, remote);
        {
            let mut missing = lock(&self.inner.missing);
            for (id, reported) in &outcome.open_reported {
                if *reported {
                    missing.remove(id);
                } else {
                    *missing.entry(id.clone()).or_default() += 1;
                }
            }
        }
        let mut report = ScanReport {
            revision: previous.revision,
            ..ScanReport::default()
        };
        for event in &outcome.events {
            match event {
                DeviceEvent::Added(_) => report.added += 1,
                DeviceEvent::Removed(_) => report.removed += 1,
                DeviceEvent::Changed { .. } => report.changed += 1,
            }
        }
        let changed = !outcome.events.is_empty() || outcome.drivers != previous.drivers;
        let revision = previous.revision + u64::from(changed);
        report.revision = revision;
        *lock(&self.inner.list) = Arc::new(DeviceList {
            revision,
            last_scan: Some(SystemTime::now()),
            devices: outcome.devices,
            drivers: outcome.drivers,
        });
        for event in outcome.events {
            log_event(&event);
            self.inner.events.publish(event);
        }
        report
    }

    /// Asks the discovery thread for a scan now. Requests made while one is pending are merged
    /// into it. `false` when the discovery thread is not running.
    #[must_use]
    pub fn request_rescan(&self) -> bool {
        match lock(&self.inner.commands).as_ref() {
            Some(sender) => match sender.try_send(Command::Rescan) {
                Ok(()) | Err(TrySendError::Full(_)) => true,
                Err(TrySendError::Disconnected(_)) => false,
            },
            None => false,
        }
    }

    /// Connect of a driver; `None` when the driver has no entry point. Used only by connection
    /// management, on a device worker thread.
    pub(crate) fn connector(&self, driver: DriverId) -> Option<ConnectFn> {
        self.inner.connectors.get(&driver).cloned()
    }

    /// Usage recorded for a device (`Closed` when none).
    #[must_use]
    pub fn usage(&self, id: &DeviceId) -> Usage {
        lock(&self.inner.usage)
            .get(id)
            .copied()
            .unwrap_or(Usage::Closed)
    }

    /// Installs the command queue of the discovery thread (`None` when it could not start).
    pub(crate) fn set_commands(&self, sender: Option<SyncSender<Command>>) {
        *lock(&self.inner.commands) = sender;
    }

    /// Removes the command queue of the discovery thread, which is stopping.
    pub(crate) fn take_commands(&self) -> Option<SyncSender<Command>> {
        lock(&self.inner.commands).take()
    }
}

impl std::fmt::Debug for DeviceManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceManager")
            .field("settings", &self.inner.settings)
            .field("list", &self.list())
            .finish_non_exhaustive()
    }
}

fn log_event(event: &DeviceEvent) {
    let entry = event.entry();
    let d = &entry.descriptor;
    sdr_log!(
        info,
        device = entry.id.as_str(),
        driver = d.driver.as_str(),
        manufacturer = d.manufacturer.as_str(),
        model = d.model.as_str(),
        serial = d.serial.as_deref().unwrap_or("none"),
        path = d.path.as_str(),
        simulated = d.simulated,
        stable_identifier = entry.stable_identifier,
        "device {}",
        event.kind()
    );
}

/// What a scan produced.
struct Outcome {
    devices: Vec<Arc<DeviceEntry>>,
    drivers: Vec<DriverStatus>,
    events: Vec<DeviceEvent>,
    /// Open devices whose driver was enumerated successfully in this scan, and whether it
    /// reported them.
    open_reported: Vec<(DeviceId, bool)>,
}

/// State of one driver between scans.
struct Slot {
    source: DriverSource,
    worker: Option<Worker>,
    /// Units of the last successful enumeration, identified, before the merge.
    known: Vec<DeviceEntry>,
    state: StandardState,
    postponed: bool,
    /// Whether the driver was enumerated successfully in the last scan.
    enumerated: bool,
}

/// What happened to a driver in one scan.
enum Step {
    /// Not enumerated: not compiled, not implemented, or simulated units disabled.
    Skipped,
    /// Enumeration not started because a unit streams.
    Postponed,
    /// Enumeration requested and waiting for the reply.
    Requested,
    /// The previous enumeration has not returned yet.
    StillRunning,
    /// The reply arrived.
    Done(DiscoveryResult),
}

struct Scanner {
    slots: Vec<Slot>,
    settings: DiscoverySettings,
    scan: u64,
    replies: SyncSender<WorkerReply>,
    inbox: Receiver<WorkerReply>,
}

impl Scanner {
    fn new(sources: Vec<DriverSource>, settings: DiscoverySettings) -> Self {
        // At most one reply in flight per worker, plus one abandoned reply per worker.
        let (replies, inbox) = sync_channel(sources.len().max(1) * 2);
        let slots = sources
            .into_iter()
            .map(|source| Slot {
                state: initial_state(&source, &settings),
                source,
                worker: None,
                known: Vec::new(),
                postponed: false,
                enumerated: false,
            })
            .collect();
        Self {
            slots,
            settings,
            scan: 0,
            replies,
            inbox,
        }
    }

    fn statuses(&self) -> Vec<DriverStatus> {
        self.slots
            .iter()
            .map(|slot| DriverStatus {
                id: slot.source.id(),
                state: slot.state.clone(),
                devices: 0,
                scan_postponed: slot.postponed,
            })
            .collect()
    }

    fn scan(
        &mut self,
        previous: &DeviceList,
        usage: &HashMap<DeviceId, Usage>,
        remote: Vec<DeviceEntry>,
    ) -> Outcome {
        self.scan += 1;
        let scan = self.scan;
        // Replies of enumerations abandoned by earlier scans: the worker is free again, the
        // result is out of date.
        while self.inbox.try_recv().is_ok() {}

        let streaming = streaming_drivers(previous, usage);
        let mut steps: Vec<Step> = Vec::with_capacity(self.slots.len());
        for (index, slot) in self.slots.iter_mut().enumerate() {
            steps.push(start(
                index,
                slot,
                &streaming,
                scan,
                &self.settings,
                &self.replies,
            ));
        }
        self.collect(&mut steps, scan);

        for (slot, step) in self.slots.iter_mut().zip(steps) {
            apply(slot, step, &self.settings);
        }
        self.assemble(previous, usage, remote)
    }

    /// Waits for the requested enumerations until the scan time limit.
    fn collect(&self, steps: &mut [Step], scan: u64) {
        let deadline = Instant::now() + self.settings.scan_timeout;
        let mut waiting = steps
            .iter()
            .filter(|s| matches!(s, Step::Requested))
            .count();
        while waiting > 0 {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.inbox.recv_timeout(left) {
                Ok((index, reply_scan, result)) => {
                    if reply_scan == scan
                        && let Some(step @ Step::Requested) = steps.get_mut(index)
                    {
                        *step = Step::Done(result);
                        waiting -= 1;
                    }
                }
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break,
            }
        }
    }

    /// The new list from the drivers' known units, the configured remote sources, the open
    /// devices and the previous list.
    fn assemble(
        &mut self,
        previous: &DeviceList,
        usage: &HashMap<DeviceId, Usage>,
        remote: Vec<DeviceEntry>,
    ) -> Outcome {
        let alternatives: HashSet<DriverId> = self
            .slots
            .iter()
            .filter(|s| s.source.is_alternative())
            .map(|s| s.source.id())
            .collect();
        let all: Vec<DeviceEntry> = self
            .slots
            .iter()
            .flat_map(|s| s.known.iter().cloned())
            .collect();
        let mut merged = merge_alternatives(all, |d| alternatives.contains(&d));
        let enumerated: HashSet<DriverId> = self
            .slots
            .iter()
            .filter(|s| s.enumerated)
            .map(|s| s.source.id())
            .collect();
        // A remote source is configured, never reported by a Discovery: the loss rule "absent
        // from two scans" does not apply to it (ADR-034 decision 3).
        let open_reported: Vec<(DeviceId, bool)> = previous
            .devices
            .iter()
            .filter(|d| {
                !d.is_remote()
                    && usage.contains_key(&d.id)
                    && enumerated.contains(&d.descriptor.driver)
            })
            .map(|d| (d.id.clone(), merged.iter().any(|m| m.id == d.id)))
            .collect();
        for entry in remote {
            if !merged.iter().any(|m| m.id == entry.id) {
                merged.push(entry);
            }
        }

        let previous_by_id: HashMap<&DeviceId, &Arc<DeviceEntry>> =
            previous.devices.iter().map(|d| (&d.id, d)).collect();
        let mut devices: Vec<Arc<DeviceEntry>> = Vec::with_capacity(merged.len());
        for entry in merged {
            let in_use = usage.contains_key(&entry.id);
            match previous_by_id.get(&entry.id) {
                // An open device keeps the entry the manager has, except the listing of a remote
                // source: its reachability changes while it is open (a reconnection that
                // succeeds clears it) and is built from the configuration, never from the unit.
                Some(old) if in_use && entry.remote.is_some() && old.remote != entry.remote => {
                    let mut kept = DeviceEntry::clone(old);
                    kept.remote = entry.remote;
                    devices.push(Arc::new(kept));
                }
                Some(old) if in_use => devices.push(Arc::clone(old)),
                Some(old) if ***old == entry => devices.push(Arc::clone(old)),
                _ => devices.push(Arc::new(entry)),
            }
        }
        // Open devices stay listed even when their driver no longer reports them.
        for old in &previous.devices {
            if usage.contains_key(&old.id) && !devices.iter().any(|d| d.id == old.id) {
                devices.push(Arc::clone(old));
            }
        }
        devices.sort_by(|a, b| {
            driver_rank(a.descriptor.driver)
                .cmp(&driver_rank(b.descriptor.driver))
                .then_with(|| a.id.cmp(&b.id))
        });

        let mut events = Vec::new();
        for old in &previous.devices {
            if !devices.iter().any(|d| d.id == old.id) {
                events.push(DeviceEvent::Removed(Arc::clone(old)));
            }
        }
        for current in &devices {
            match previous_by_id.get(&current.id) {
                None => events.push(DeviceEvent::Added(Arc::clone(current))),
                Some(old) if !Arc::ptr_eq(old, current) => events.push(DeviceEvent::Changed {
                    previous: Arc::clone(old),
                    current: Arc::clone(current),
                }),
                Some(_) => {}
            }
        }

        let drivers = self
            .slots
            .iter()
            .map(|slot| DriverStatus {
                id: slot.source.id(),
                state: slot.state.clone(),
                devices: devices
                    .iter()
                    .filter(|d| d.descriptor.driver == slot.source.id())
                    .count(),
                scan_postponed: slot.postponed,
            })
            .collect();
        Outcome {
            devices,
            drivers,
            events,
            open_reported,
        }
    }
}

/// Starts the enumeration of one driver, if it is due.
fn start(
    index: usize,
    slot: &mut Slot,
    streaming: &HashSet<DriverId>,
    scan: u64,
    settings: &DiscoverySettings,
    replies: &SyncSender<WorkerReply>,
) -> Step {
    let id = slot.source.id();
    if !slot.source.can_discover()
        || (id == DriverId::Simulated && !settings.simulated_devices_enabled)
    {
        return Step::Skipped;
    }
    if streaming.contains(&id) && !slot.source.discovery_while_streaming() {
        return Step::Postponed;
    }
    if slot.worker.is_none() {
        match Worker::spawn(index, &slot.source, replies.clone()) {
            Ok(worker) => slot.worker = worker,
            Err(error) => {
                sdr_log!(warn, driver = id.as_str(), %error, "cannot start the enumeration worker");
                return Step::Done(Err(SdrHalError::DriverUnavailable));
            }
        }
    }
    match &slot.worker {
        Some(worker) if worker.request(scan) => Step::Requested,
        Some(_) => Step::StillRunning,
        None => Step::Skipped,
    }
}

fn driver_rank(id: DriverId) -> usize {
    DriverId::ALL
        .iter()
        .position(|d| *d == id)
        .unwrap_or(usize::MAX)
}

/// Drivers that must not be enumerated now: the driver of each streaming device and the
/// alternative drivers that also reach it.
fn streaming_drivers(previous: &DeviceList, usage: &HashMap<DeviceId, Usage>) -> HashSet<DriverId> {
    let mut drivers = HashSet::new();
    for device in previous.devices.iter().filter(|d| !d.is_remote()) {
        if usage.get(&device.id) == Some(&Usage::Streaming) {
            drivers.insert(device.descriptor.driver);
            drivers.extend(device.alternative_drivers.iter().copied());
        }
    }
    drivers
}

fn initial_state(source: &DriverSource, settings: &DiscoverySettings) -> StandardState {
    if source.id() == DriverId::Simulated
        && source.can_discover()
        && !settings.simulated_devices_enabled
    {
        StandardState::Stopped
    } else {
        source.registry_state().clone()
    }
}

/// Applies the result of one driver's step to its slot, logging a state change once.
fn apply(slot: &mut Slot, step: Step, settings: &DiscoverySettings) {
    let id = slot.source.id();
    let previous_state = slot.state.clone();
    let previous_postponed = slot.postponed;
    slot.postponed = matches!(step, Step::Postponed);
    slot.enumerated = matches!(step, Step::Done(Ok(_)));
    match step {
        Step::Skipped => {
            slot.known.clear();
            slot.state = initial_state(&slot.source, settings);
        }
        // The devices stay as last seen.
        Step::Postponed => {}
        Step::Requested | Step::StillRunning => {
            slot.state = StandardState::Warning(StateReason::new(
                DISCOVERY_TIMEOUT_CODE,
                "The driver did not finish listing its devices in time.",
            ));
        }
        Step::Done(Ok(descriptors)) => {
            slot.known = identify(
                id,
                accepted(id, descriptors, settings.simulated_devices_enabled),
            );
            slot.state = StandardState::Available;
        }
        Step::Done(Err(error)) => {
            // The devices stay as last seen; only a successful enumeration changes them.
            let reason = StateReason::new(error.code(), error.to_string());
            slot.state = match error {
                SdrHalError::PermissionDenied => StandardState::Warning(reason),
                _ => StandardState::Error(reason),
            };
        }
    }
    if slot.state != previous_state {
        if let Some(reason) = slot.state.reason() {
            sdr_log!(
                warn,
                driver = id.as_str(),
                state = slot.state.name(),
                code = reason.code(),
                "driver discovery: {}",
                reason.message()
            );
        } else {
            sdr_log!(
                info,
                driver = id.as_str(),
                state = slot.state.name(),
                "driver discovery state"
            );
        }
    }
    if slot.postponed && !previous_postponed {
        sdr_log!(
            info,
            driver = id.as_str(),
            "driver discovery postponed while one of its devices streams"
        );
    }
}

/// The descriptors of one enumeration that may enter the list: the driver is the one enumerated,
/// a unit of the simulated driver is always flagged as simulated, simulated units only when
/// enabled, at most [`MAX_DEVICES_PER_DRIVER`].
fn accepted(
    id: DriverId,
    descriptors: Vec<DeviceDescriptor>,
    simulated_enabled: bool,
) -> Vec<DeviceDescriptor> {
    let reported = descriptors.len();
    let accepted: Vec<DeviceDescriptor> = descriptors
        .into_iter()
        .map(|mut d| {
            d.driver = id;
            d.simulated |= id == DriverId::Simulated;
            d
        })
        .filter(|d| simulated_enabled || !d.simulated)
        .take(MAX_DEVICES_PER_DRIVER)
        .collect();
    if reported > MAX_DEVICES_PER_DRIVER {
        sdr_log!(
            warn,
            driver = id.as_str(),
            reported,
            kept = MAX_DEVICES_PER_DRIVER,
            "driver reported more devices than the limit"
        );
    }
    accepted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_interval_comes_from_the_section_inside_its_limits() {
        let mut sdr = Sdr::default();
        assert_eq!(
            DiscoverySettings::from_config(&sdr).scan_interval,
            Duration::from_secs(3)
        );
        sdr.scan_interval_seconds = 0;
        assert_eq!(
            DiscoverySettings::from_config(&sdr).scan_interval,
            Duration::from_secs(1)
        );
        sdr.scan_interval_seconds = 3600;
        assert_eq!(
            DiscoverySettings::from_config(&sdr).scan_interval,
            Duration::from_secs(60)
        );
        assert!(!DiscoverySettings::default().simulated_devices_enabled);
        assert_eq!(
            DiscoverySettings::default().scan_timeout,
            DEFAULT_SCAN_TIMEOUT
        );
    }

    #[test]
    fn simulated_descriptors_are_flagged_and_filtered() {
        let unit = |simulated| DeviceDescriptor {
            driver: DriverId::RtlSdr,
            manufacturer: String::new(),
            model: String::new(),
            serial: None,
            path: "p".to_owned(),
            simulated,
        };
        let kept = accepted(DriverId::Simulated, vec![unit(false)], true);
        assert!(kept[0].simulated);
        assert_eq!(kept[0].driver, DriverId::Simulated);
        assert_eq!(
            accepted(DriverId::Simulated, vec![unit(false)], false).len(),
            0
        );
        assert_eq!(
            accepted(DriverId::RtlSdr, vec![unit(true), unit(false)], false).len(),
            1
        );
        let many = vec![unit(false); MAX_DEVICES_PER_DRIVER + 5];
        assert_eq!(
            accepted(DriverId::RtlSdr, many, false).len(),
            MAX_DEVICES_PER_DRIVER
        );
    }
}
