// SPDX-License-Identifier: GPL-3.0-or-later

//! The discovery thread: periodic scans and manual rescans, on a dedicated named thread (never
//! the acquisition thread, never a runtime worker; `docs/architecture/threading.md`).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::thread::{self, JoinHandle};

use swr_core::{Service, ServiceError, ShutdownSignal};

use crate::discovery::{Command, DeviceManager};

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
