// SPDX-License-Identifier: GPL-3.0-or-later

//! The sampling service: one task per interval group, started and stopped by the composition
//! root. The sources run in the blocking pool of the runtime, never on an acquisition thread and
//! never on an asynchronous worker.

use swr_core::{Service, ServiceError, ShutdownSignal};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

use crate::monitor::Monitor;
use crate::source::IntervalGroup;

/// The monitoring service.
pub struct MonitorService {
    monitor: Monitor,
    running: Option<Running>,
}

struct Running {
    runtime: Handle,
    tasks: Vec<JoinHandle<()>>,
}

impl MonitorService {
    /// A service sampling the sources registered in `monitor`.
    #[must_use]
    pub fn new(monitor: Monitor) -> Self {
        Self {
            monitor,
            running: None,
        }
    }
}

impl Service for MonitorService {
    fn name(&self) -> &'static str {
        "swr-monitor"
    }

    /// Must run inside the asynchronous runtime. Takes the first sample of every group at once, so
    /// the interface has values right after the start.
    fn start(&mut self, shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        if self.running.is_some() {
            return Err(ServiceError::new("the monitoring is already started"));
        }
        let runtime = Handle::try_current()
            .map_err(|_| ServiceError::new("the monitoring must start inside the runtime"))?;
        let tasks = self
            .monitor
            .groups_in_use()
            .into_iter()
            .map(|group| runtime.spawn(run_group(self.monitor.clone(), group, shutdown.clone())))
            .collect();
        self.running = Some(Running { runtime, tasks });
        Ok(())
    }

    /// Must not run on a runtime thread, as the composition root guarantees.
    fn stop(&mut self) {
        if let Some(Running { runtime, tasks }) = self.running.take() {
            runtime.block_on(async {
                for task in tasks {
                    let _ = task.await;
                }
            });
        }
    }
}

async fn run_group(monitor: Monitor, group: IntervalGroup, shutdown: ShutdownSignal) {
    loop {
        let sampling = monitor.clone();
        // The sources read the system and may block: the blocking pool, not a worker.
        let task = tokio::task::spawn_blocking(move || sampling.sample_group(group));
        if task.await.is_err() {
            // The sampling itself isolates failing sources; reaching this means the pool shut
            // down, so there is nothing left to do.
            return;
        }
        tokio::select! {
            biased;
            () = shutdown.wait() => return,
            () = tokio::time::sleep(monitor.next_period(group)) => {}
        }
    }
}
