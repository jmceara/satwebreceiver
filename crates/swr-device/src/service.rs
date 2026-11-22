// SPDX-License-Identifier: GPL-3.0-or-later

//! The services of the device manager: the discovery thread (periodic scans and manual rescans)
//! and connection management (connect at startup, release at shutdown). Each runs on dedicated
//! named threads, never the acquisition thread, never a runtime worker
//! (`docs/architecture/threading.md`).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use swr_core::{Service, ServiceError, ShutdownSignal};

use crate::discovery::{Command, DeviceManager};
use crate::identity::DeviceId;
use crate::manager::ConnectionManager;

/// Name of the discovery thread.
pub const THREAD_NAME: &str = "swr-discovery";

/// The discovery service: scans at start, then every scan interval and on request, until stopped
/// or until the shutdown signal.
#[derive(Debug)]
pub struct DiscoveryService {
    manager: DeviceManager,
    stopping: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl DiscoveryService {
    /// The service of `manager`.
    #[must_use]
    pub fn new(manager: DeviceManager) -> Self {
        Self {
            manager,
            stopping: Arc::new(AtomicBool::new(false)),
            thread: None,
        }
    }

    /// The manager this service scans for.
    #[must_use]
    pub fn manager(&self) -> &DeviceManager {
        &self.manager
    }
}

impl Service for DiscoveryService {
    fn name(&self) -> &'static str {
        "device-discovery"
    }

    fn start(&mut self, shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        if self.thread.is_some() {
            return Ok(());
        }
        // One pending command is enough: rescans requested meanwhile are merged into it.
        let (sender, commands) = sync_channel(1);
        self.stopping.store(false, Ordering::Release);
        self.manager.set_commands(Some(sender));
        let manager = self.manager.clone();
        let stopping = Arc::clone(&self.stopping);
        let handle = thread::Builder::new()
            .name(THREAD_NAME.to_owned())
            .spawn(move || run(&manager, &commands, &stopping, &shutdown))
            .map_err(|error| {
                self.manager.set_commands(None);
                ServiceError::new(format!("cannot start the discovery thread: {error}"))
            })?;
        self.thread = Some(handle);
        Ok(())
    }

    fn stop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        if let Some(sender) = self.manager.take_commands() {
            // A full queue holds a rescan that wakes the thread anyway; a disconnected one means
            // the thread has ended already.
            let _ = sender.try_send(Command::Stop);
        }
        if let Some(handle) = self.thread.take() {
            // A panic of the thread was reported by the panic hook; nothing more to do here.
            let _ = handle.join();
        }
    }
}

fn run(
    manager: &DeviceManager,
    commands: &Receiver<Command>,
    stopping: &AtomicBool,
    shutdown: &ShutdownSignal,
) {
    let interval = manager.settings().scan_interval;
    loop {
        if stopping.load(Ordering::Acquire) || shutdown.is_triggered() {
            return;
        }
        manager.scan_now();
        match commands.recv_timeout(interval) {
            Ok(Command::Rescan) | Err(RecvTimeoutError::Timeout) => {}
            Ok(Command::Stop) | Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Name of the thread that connects the devices stored with `connectAtStartup`.
pub const STARTUP_THREAD_NAME: &str = "swr-dev-startup";

/// Longest wait for the device workers to release their devices at shutdown.
pub const RELEASE_TIMEOUT: Duration = Duration::from_secs(5);

/// How often the startup thread looks for the devices it still has to connect.
const STARTUP_POLL: Duration = Duration::from_millis(250);

/// Connection management as a service: connects the devices stored with `connectAtStartup` once
/// discovery lists them (each once: a failure is reported in its state, not retried), and at
/// shutdown stops every stream and releases every device.
#[derive(Debug)]
pub struct ConnectionService {
    manager: ConnectionManager,
    stopping: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl ConnectionService {
    /// The service of `manager`.
    #[must_use]
    pub fn new(manager: ConnectionManager) -> Self {
        Self {
            manager,
            stopping: Arc::new(AtomicBool::new(false)),
            thread: None,
        }
    }

    /// The manager this service runs.
    #[must_use]
    pub fn manager(&self) -> &ConnectionManager {
        &self.manager
    }
}

impl Service for ConnectionService {
    fn name(&self) -> &'static str {
        "device-connections"
    }

    fn start(&mut self, shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        if self.thread.is_some() {
            return Ok(());
        }
        let pending = self.manager.startup_devices();
        if pending.is_empty() {
            return Ok(());
        }
        self.stopping.store(false, Ordering::Release);
        let manager = self.manager.clone();
        let stopping = Arc::clone(&self.stopping);
        let handle = thread::Builder::new()
            .name(STARTUP_THREAD_NAME.to_owned())
            .spawn(move || connect_at_startup(&manager, pending, &stopping, &shutdown))
            .map_err(|error| {
                ServiceError::new(format!("cannot start the startup connections: {error}"))
            })?;
        self.thread = Some(handle);
        Ok(())
    }

    fn stop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        if let Some(handle) = self.thread.take() {
            // A panic of the thread was reported by the panic hook; nothing more to do here.
            let _ = handle.join();
        }
        self.manager.shutdown(RELEASE_TIMEOUT);
    }
}

fn connect_at_startup(
    manager: &ConnectionManager,
    mut pending: Vec<DeviceId>,
    stopping: &AtomicBool,
    shutdown: &ShutdownSignal,
) {
    while !pending.is_empty() {
        if stopping.load(Ordering::Acquire) || shutdown.is_triggered() {
            return;
        }
        let list = manager.devices().list();
        pending.retain(|id| {
            if list.device(id).is_none() {
                return true;
            }
            // A remote source whose server is off is `Reconnecting` from here (ADR-034).
            if let Err(error) = manager.connect_automatic(id) {
                tracing::warn!(
                    category = "SDR",
                    device = id.as_str(),
                    code = error.code(),
                    "connect at startup: {error}"
                );
            }
            false
        });
        thread::sleep(STARTUP_POLL);
    }
}
