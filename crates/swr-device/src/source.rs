// SPDX-License-Identifier: GPL-3.0-or-later

//! Driver sources: what the device manager knows of each driver, and the enumeration worker that
//! runs a driver's Discovery away from the discovery thread so that a slow or hung library never
//! holds the other drivers back.

use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::thread;

use swr_core::StandardState;
use swr_sdr_hal::contract::{DriverEntryPoint, Operation, RemoteEndpoint};
use swr_sdr_hal::{Device, DeviceDescriptor, DriverEntry, DriverId, SdrHalError, known_drivers};

/// Result of one Discovery call.
pub(crate) type DiscoveryResult = Result<Vec<DeviceDescriptor>, SdrHalError>;

/// Result of one Connect call.
pub(crate) type ConnectResult = Result<Box<dyn Device>, SdrHalError>;

type DiscoverFn = Arc<dyn Fn() -> DiscoveryResult + Send + Sync>;

/// Connect of one driver, called only by connection management on a device worker thread.
pub(crate) type ConnectFn = Arc<dyn Fn(&DeviceDescriptor) -> ConnectResult + Send + Sync>;

/// Connect of a remote source (contract 1.2), called only by connection management on a device
/// worker thread with the endpoint configured at that moment.
pub(crate) type ConnectRemoteFn = Arc<dyn Fn(&RemoteEndpoint) -> ConnectResult + Send + Sync>;

/// A driver as the device manager sees it: identifier, registry state, Discovery and the two
/// declarations of the registry that discovery depends on.
#[derive(Clone)]
pub struct DriverSource {
    id: DriverId,
    state: StandardState,
    discover: Option<DiscoverFn>,
    connect: Option<ConnectFn>,
    connect_remote: Option<ConnectRemoteFn>,
    discovery_while_streaming: bool,
    alternative: bool,
}

impl DriverSource {
    /// The source of a registry entry. A driver that is not compiled (`Unsupported`) or has no
    /// entry point (`Not Implemented`) is listed with that state and never enumerated.
    #[must_use]
    pub fn from_registry(entry: &DriverEntry) -> Self {
        let point = entry.entry_point().ok();
        let discover = point.map(|point| {
            let discover: DiscoverFn = Arc::new(move || point.discover());
            discover
        });
        let connect = point.map(|point| {
            let connect: ConnectFn = Arc::new(move |descriptor| point.connect(descriptor));
            connect
        });
        let connect_remote = point.filter(DriverEntryPoint::is_remote).map(|point| {
            let connect: ConnectRemoteFn = Arc::new(move |endpoint| point.connect_remote(endpoint));
            connect
        });
        Self {
            id: entry.id(),
            state: entry.state(),
            discover,
            connect,
            connect_remote,
            discovery_while_streaming: entry.info().discovery_while_streaming,
            alternative: entry.info().alternative,
        }
    }

    /// Every driver of the registry, in registry order, compiled or not.
    #[must_use]
    pub fn registry() -> Vec<Self> {
        known_drivers().iter().map(Self::from_registry).collect()
    }

    /// A stub driver for tests: Discovery is `discover`; the driver is `Available`. Without
    /// [`DriverSource::with_connect`] its units cannot be opened (`sdr.driver_unavailable`).
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn stub(
        id: DriverId,
        discovery_while_streaming: bool,
        alternative: bool,
        discover: impl Fn() -> DiscoveryResult + Send + Sync + 'static,
    ) -> Self {
        Self {
            id,
            state: StandardState::Available,
            discover: Some(Arc::new(discover)),
            connect: None,
            connect_remote: None,
            discovery_while_streaming,
            alternative,
        }
    }

    /// A stub remote driver for tests: it discovers nothing and opens the configured sources of
    /// driver `id` with `connect_remote` (a minimal protocol over the test server of task 279).
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn stub_remote(
        id: DriverId,
        connect_remote: impl Fn(&RemoteEndpoint) -> ConnectResult + Send + Sync + 'static,
    ) -> Self {
        Self {
            id,
            state: StandardState::Available,
            discover: None,
            connect: None,
            connect_remote: Some(Arc::new(connect_remote)),
            discovery_while_streaming: true,
            alternative: false,
        }
    }

    /// A driver of the registry state `state` with no entry point (tests: a remote source whose
    /// driver is not compiled or not implemented).
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn without_entry_point(id: DriverId, state: StandardState) -> Self {
        Self {
            id,
            state,
            discover: None,
            connect: None,
            connect_remote: None,
            discovery_while_streaming: true,
            alternative: false,
        }
    }

    /// The stub with Connect `connect` (tests).
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn with_connect(
        mut self,
        connect: impl Fn(&DeviceDescriptor) -> ConnectResult + Send + Sync + 'static,
    ) -> Self {
        self.connect = Some(Arc::new(connect));
        self
    }

    /// Connect of the driver; `None` when it has no entry point.
    pub(crate) fn connector(&self) -> Option<ConnectFn> {
        self.connect.clone()
    }

    /// Remote Connect of the driver; `None` unless it opens remote sources.
    pub(crate) fn remote_connector(&self) -> Option<ConnectRemoteFn> {
        self.connect_remote.clone()
    }

    /// Whether the driver opens remote sources.
    #[must_use]
    pub fn is_remote(&self) -> bool {
        self.connect_remote.is_some()
    }

    /// Identifier of the driver.
    #[must_use]
    pub fn id(&self) -> DriverId {
        self.id
    }

    /// State of the driver in the registry.
    #[must_use]
    pub fn registry_state(&self) -> &StandardState {
        &self.state
    }

    /// Whether the driver can be enumerated (it has a Discovery).
    #[must_use]
    pub fn can_discover(&self) -> bool {
        self.discover.is_some()
    }

    /// Whether Discovery may run while one of its units streams.
    #[must_use]
    pub fn discovery_while_streaming(&self) -> bool {
        self.discovery_while_streaming
    }

    /// Whether the driver is an alternative path to units of native drivers.
    #[must_use]
    pub fn is_alternative(&self) -> bool {
        self.alternative
    }
}

impl std::fmt::Debug for DriverSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DriverSource")
            .field("id", &self.id)
            .field("state", &self.state)
            .field("can_discover", &self.can_discover())
            .field("remote", &self.is_remote())
            .field("discovery_while_streaming", &self.discovery_while_streaming)
            .field("alternative", &self.alternative)
            .finish_non_exhaustive()
    }
}

/// A result coming back from a worker: source index, scan number, result.
pub(crate) type WorkerReply = (usize, u64, DiscoveryResult);

/// The enumeration worker of one driver: a named thread that runs Discovery on request. At most
/// one request is outstanding (`busy`), so enumerations of a driver never overlap, even when a
/// scan abandoned a call that has not returned yet.
pub(crate) struct Worker {
    requests: SyncSender<u64>,
    busy: Arc<AtomicBool>,
}

impl Worker {
    /// Starts the worker of `source` (index `index`), replying on `replies`.
    pub(crate) fn spawn(
        index: usize,
        source: &DriverSource,
        replies: SyncSender<WorkerReply>,
    ) -> std::io::Result<Option<Self>> {
        let Some(discover) = source.discover.clone() else {
            return Ok(None);
        };
        let (requests, receiver) = sync_channel::<u64>(1);
        let busy = Arc::new(AtomicBool::new(false));
        let worker_busy = Arc::clone(&busy);
        thread::Builder::new()
            .name(format!("swr-disc-{}", source.id.as_str()))
            .spawn(move || run_worker(index, &discover, &receiver, &replies, &worker_busy))?;
        Ok(Some(Self { requests, busy }))
    }

    /// Asks for one enumeration tagged `scan`. `false` when the worker is still running an
    /// earlier one, or gone.
    pub(crate) fn request(&self, scan: u64) -> bool {
        if self.busy.swap(true, Ordering::AcqRel) {
            return false;
        }
        match self.requests.try_send(scan) {
            Ok(()) => true,
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => {
                self.busy.store(false, Ordering::Release);
                false
            }
        }
    }
}

fn run_worker(
    index: usize,
    discover: &DiscoverFn,
    requests: &Receiver<u64>,
    replies: &SyncSender<WorkerReply>,
    busy: &AtomicBool,
) {
    // Ends when the manager drops the request side.
    while let Ok(scan) = requests.recv() {
        let result = panic::catch_unwind(AssertUnwindSafe(|| discover())).unwrap_or_else(|_| {
            Err(SdrHalError::LibraryError {
                operation: Operation::Discovery,
                code: "panic",
                context: "the driver panicked during Discovery".to_owned(),
            })
        });
        // Cleared before replying, so that a scan that receives the reply sees the worker free.
        busy.store(false, Ordering::Release);
        if replies.send((index, scan, result)).is_err() {
            return;
        }
    }
}
