// SPDX-License-Identifier: GPL-3.0-or-later

//! The backups at the composition root (task 030): started over the database and the
//! configuration manager, postponing the automatic backup while products wait to be written, their
//! events written to the log (Storage category), and stopped before the database. Starting never
//! stops the application: without the backups the backup resources answer `not implemented`.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use swr_config::ConfigManager;
use swr_core::{EventBus, Service, ServiceError, ShutdownSignal, Subscription, ThreadManager};
use swr_storage::ProductStore;
use swr_storage::backup::archive::Limits;
use swr_storage::backup::{BackupEvent, BackupOptions, Backups};
use swr_storage::db::Database;
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

const EVENT_QUEUE: usize = 64;

/// Starts the backups.
#[must_use]
pub fn start(
    database: &Database,
    store: Option<&ProductStore>,
    data_dir: PathBuf,
    configuration: &Arc<ConfigManager>,
    threads: &ThreadManager,
) -> Option<BackupService> {
    let events = EventBus::<BackupEvent>::new();
    let subscription = events.subscribe(EVENT_QUEUE);
    let busy_store = store.cloned();
    let options = BackupOptions {
        data_dir,
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        limits: Limits::default(),
        // Product writes come first: the automatic backup waits while products are queued.
        busy: Arc::new(move || busy_store.as_ref().is_some_and(|s| s.status().queued > 0)),
        events: events.clone(),
    };
    match Backups::start(
        database.clone(),
        Arc::clone(configuration),
        options,
        threads,
    ) {
        Ok(backups) => Some(BackupService {
            backups,
            events: Some(subscription),
            bus: events,
            task: None,
        }),
        Err(error) => {
            swr_logging::storage!(warn, %error, "the backups could not start");
            None
        }
    }
}

/// The service that logs the backup events and stops the backup thread.
pub struct BackupService {
    backups: Backups,
    events: Option<Subscription<BackupEvent>>,
    /// The bus of the events, for the alerts (task 314).
    bus: EventBus<BackupEvent>,
    task: Option<(Handle, JoinHandle<()>)>,
}

impl BackupService {
    /// The bus of the backup events, for the alerts.
    #[must_use]
    pub fn events(&self) -> EventBus<BackupEvent> {
        self.bus.clone()
    }

    /// The backups, for the Web API.
    #[must_use]
    pub fn backups(&self) -> Backups {
        self.backups.clone()
    }
}

/// The log entry of an event: whether it is a warning, and its text (identifiers and codes only,
/// never a path).
#[must_use]
pub fn describe(event: &BackupEvent) -> (bool, String) {
    match event {
        BackupEvent::Created { id, kind, size } => (
            false,
            format!("backup {id} made ({}, {size} bytes)", kind.name()),
        ),
        BackupEvent::CreateFailed { kind, code } => (
            true,
            format!("a {} backup could not be made ({code})", kind.name()),
        ),
        BackupEvent::Postponed => (
            false,
            "the automatic backup is postponed while products are being written".to_owned(),
        ),
        BackupEvent::Removed { id, pruned } => (
            false,
            if *pruned {
                format!("backup {id} removed (beyond the number kept)")
            } else {
                format!("backup {id} removed")
            },
        ),
        BackupEvent::Verified { source, code } => match code {
            None => (false, format!("backup {source} verified: valid")),
            Some(code) => (true, format!("backup {source} verified: refused ({code})")),
        },
        BackupEvent::RestoreStarting { source } => {
            (true, format!("restore of backup {source} started"))
        }
        BackupEvent::Restored {
            source,
            safety,
            restart_required,
        } => (
            true,
            format!(
                "backup {source} restored (safety backup {safety}){}",
                if restart_required.is_empty() {
                    String::new()
                } else {
                    format!("; restart needed for {}", restart_required.join(", "))
                }
            ),
        ),
        BackupEvent::RestoreFailed {
            source,
            code,
            rolled_back,
        } => (
            true,
            format!(
                "restore of backup {source} failed ({code}){}",
                if *rolled_back {
                    "; the previous state was put back"
                } else {
                    "; nothing was changed"
                }
            ),
        ),
    }
}

impl Service for BackupService {
    fn name(&self) -> &'static str {
        "backup"
    }

    fn start(&mut self, shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        let runtime = Handle::try_current()
            .map_err(|_| ServiceError::new("the backup service must start inside the runtime"))?;
        let events = self
            .events
            .take()
            .ok_or_else(|| ServiceError::new("the backup service is already started"))?;
        let task = runtime.spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    () = shutdown.wait() => return,
                    delivery = events.recv() => {
                        let Some(delivery) = delivery else { return };
                        let (warning, text) = describe(&delivery.event);
                        if warning {
                            swr_logging::storage!(warn, "{text}");
                        } else {
                            swr_logging::storage!(info, "{text}");
                        }
                    }
                }
            }
        });
        self.task = Some((runtime, task));
        Ok(())
    }

    fn stop(&mut self) {
        // A job in progress (a restore of a large database) ends before the thread stops.
        if !self.backups.shutdown(Duration::from_secs(60)) {
            swr_logging::storage!(warn, "the backup thread did not stop in time");
        }
        if let Some((runtime, task)) = self.task.take() {
            let _ = runtime.block_on(task);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swr_storage::backup::BackupKind;

    #[test]
    fn events_are_logged_with_identifiers_and_codes() {
        let (warning, text) = describe(&BackupEvent::Created {
            id: "backup-20261125T143000Z-manual".into(),
            kind: BackupKind::Manual,
            size: 1234,
        });
        assert!(
            !warning && text.contains("backup-20261125T143000Z-manual") && text.contains("1234")
        );
        let (warning, text) = describe(&BackupEvent::RestoreFailed {
            source: "upload".into(),
            code: "storage.backup_invalid",
            rolled_back: false,
        });
        assert!(warning && text.contains("nothing was changed"), "{text}");
        let (_, text) = describe(&BackupEvent::Restored {
            source: "upload".into(),
            safety: "backup-20261125T143000Z-safety".into(),
            restart_required: vec!["network.port".into()],
        });
        assert!(text.contains("restart needed for network.port"), "{text}");
    }
}
