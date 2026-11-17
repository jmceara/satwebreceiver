// SPDX-License-Identifier: GPL-3.0-or-later

//! The retention at the composition root (task 171): started over the database and the product
//! store with the policies of the configuration (read at each use, so a saved change applies to
//! the next batch), its `product removed` events going to the image index, its runs and removals
//! written to the log (Storage category), and stopped before the store and the database. Starting
//! never stops the application: without the retention nothing is ever removed, and the retention
//! resources answer `not implemented`.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use swr_config::ConfigManager;
use swr_core::{EventBus, Service, ServiceError, ShutdownSignal, Subscription, ThreadManager};
use swr_storage::db::Database;
use swr_storage::layout::{CACHE_DIR, DERIVED_DIR};
use swr_storage::retention::{Outcome, PolicySet, Retention, RetentionEvent, RetentionOptions};
use swr_storage::{Area, ProductRemoved, ProductStore};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

/// Retention events waiting for the log (one per removed file: a run of many files may drop some
/// lines; the retention history in the database has every one).
const EVENT_QUEUE: usize = 1024;

/// Starts the retention.
#[must_use]
pub fn start(
    database: &Database,
    store: &ProductStore,
    data_dir: PathBuf,
    configuration: &Arc<ConfigManager>,
    removed: EventBus<ProductRemoved>,
    threads: &ThreadManager,
) -> Option<RetentionService> {
    let directory_store = store.clone();
    let busy_store = store.clone();
    let policies = Arc::clone(configuration);
    let events = EventBus::<RetentionEvent>::new();
    let subscription = events.subscribe(EVENT_QUEUE);
    let options = RetentionOptions {
        directories: Arc::new(move |area| match area {
            Area::Products => directory_store.directory(),
            Area::Derived => data_dir.join(DERIVED_DIR),
            Area::Cache => data_dir.join(CACHE_DIR),
        }),
        policies: Arc::new(move || {
            PolicySet::from_storage(&policies.snapshot().settings().storage)
        }),
        // Product writes come first: a run waits while products are queued.
        busy: Arc::new(move || busy_store.status().queued > 0),
        removed,
        events,
        // The lossless compaction (task 223): the image code encodes and verifies, the storage
        // replaces the file.
        compactor: Some(Arc::new(swr_image::compaction::ImageCompactor)),
    };
    match Retention::start(database.clone(), options, threads) {
        Ok(retention) => Some(RetentionService {
            retention,
            events: Some(subscription),
            task: None,
        }),
        Err(error) => {
            swr_logging::storage!(warn, %error, "the retention could not start; nothing is removed");
            None
        }
    }
}

/// The service that logs the retention events and stops the retention.
pub struct RetentionService {
    retention: Retention,
    events: Option<Subscription<RetentionEvent>>,
    task: Option<(Handle, JoinHandle<()>)>,
}

impl RetentionService {
    /// The retention, for the Web API.
    #[must_use]
    pub fn retention(&self) -> Retention {
        self.retention.clone()
    }
}

/// The log entry of an event: whether it is a warning, and its text. A removed file is named by
/// its area and its path relative to the area (never a path of the station).
#[must_use]
#[allow(clippy::too_many_lines)] // one line of text for each event
pub fn describe(event: &RetentionEvent) -> (bool, String) {
    match event {
        RetentionEvent::RunStarted {
            run,
            policy,
            trigger,
        } => (
            false,
            format!(
                "retention run {run} of policy {policy} started ({})",
                trigger.name()
            ),
        ),
        RetentionEvent::Removed {
            policy,
            criterion,
            area,
            path,
            size,
            dependant_of,
        } => (
            false,
            match dependant_of {
                None => format!(
                    "retention removed {area}/{path} ({size} bytes), policy {policy}, {criterion}"
                ),
                Some(original) => format!(
                    "retention removed {area}/{path} ({size} bytes) with its original {original}, policy {policy}, {criterion}"
                ),
            },
        ),
        RetentionEvent::RemovalFailed {
            policy,
            area,
            path,
            reason,
        } => (
            true,
            format!(
                "retention could not remove {area}/{path} ({reason}); it stays referenced, policy {policy}"
            ),
        ),
        RetentionEvent::Compacted {
            policy,
            path,
            before,
            after,
        } => (
            false,
            format!(
                "retention compacted products/{path} from {before} to {after} bytes (pixels verified identical), policy {policy}"
            ),
        ),
        RetentionEvent::CompactionSkipped {
            policy,
            path,
            reason,
        } => (
            false,
            format!(
                "retention left products/{path} as received and will not try it again ({reason}), policy {policy}"
            ),
        ),
        RetentionEvent::CompactionFailed {
            policy,
            path,
            reason,
        } => (
            true,
            format!(
                "retention could not compact products/{path} ({reason}); it stays as received, policy {policy}"
            ),
        ),
        RetentionEvent::VerifyFailed { policy, path } => (
            true,
            format!(
                "retention discarded the compacted version of products/{path}: its pixels differ from the original, which is kept, policy {policy}"
            ),
        ),
        RetentionEvent::CompactionRecovered { path, action } => (
            *action != "completed",
            format!(
                "a compaction of products/{path} cut by the last stop was settled at the start: {action}"
            ),
        ),
        RetentionEvent::RunFinished { record } => (
            matches!(record.outcome, Some(Outcome::Error)),
            format!(
                "retention run {} of policy {} ended {}: {} files {}, {} bytes released, {} left as received, {} errors{}",
                record.id,
                record.policy_id,
                record.outcome.map_or("without an outcome", Outcome::name),
                record.files_removed,
                if record.action == "compactLossless" {
                    "compacted"
                } else {
                    "removed"
                },
                record.bytes_released,
                record.files_skipped,
                record.errors,
                record
                    .outcome_detail
                    .as_ref()
                    .map(|detail| format!(" ({detail})"))
                    .unwrap_or_default()
            ),
        ),
        RetentionEvent::Recovered { runs } => (
            true,
            format!(
                "{runs} retention runs were interrupted by the last stop; the next run continues"
            ),
        ),
    }
}

impl Service for RetentionService {
    fn name(&self) -> &'static str {
        "retention"
    }

    fn start(&mut self, shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        let runtime = Handle::try_current().map_err(|_| {
            ServiceError::new("the retention service must start inside the runtime")
        })?;
        let events = self
            .events
            .take()
            .ok_or_else(|| ServiceError::new("the retention service is already started"))?;
        let task = runtime.spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    () = shutdown.wait() => return,
                    delivery = events.recv() => {
                        let Some(delivery) = delivery else { return };
                        let (warning, text) = describe(&delivery.event);
                        if matches!(delivery.event, RetentionEvent::VerifyFailed { .. }) {
                            swr_logging::storage!(error, "{text}");
                        } else if warning {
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
        if !self.retention.shutdown(Duration::from_secs(10)) {
            swr_logging::storage!(warn, "the retention thread did not stop in time");
        }
        if let Some((runtime, task)) = self.task.take() {
            let _ = runtime.block_on(task);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_removal_is_logged_with_its_file_policy_criterion_and_size() {
        let (warning, text) = describe(&RetentionEvent::Removed {
            policy: "old-images".to_owned(),
            criterion: "maxAgeDays=30".to_owned(),
            area: "products",
            path: "goes-19/2026/11/01/image/a.png".to_owned(),
            size: 1234,
            dependant_of: None,
        });
        assert!(!warning);
        for part in [
            "products/goes-19/2026/11/01/image/a.png",
            "1234 bytes",
            "old-images",
            "maxAgeDays=30",
        ] {
            assert!(text.contains(part), "{part} in {text}");
        }
        let (warning, text) = describe(&RetentionEvent::Compacted {
            policy: "compact".to_owned(),
            path: "goes-19/2026/11/01/image/a.png".to_owned(),
            before: 2000,
            after: 1500,
        });
        assert!(!warning);
        for part in [
            "products/goes-19/2026/11/01/image/a.png",
            "2000",
            "1500",
            "compact",
        ] {
            assert!(text.contains(part), "{part} in {text}");
        }
        let (warning, text) = describe(&RetentionEvent::VerifyFailed {
            policy: "compact".to_owned(),
            path: "x.png".to_owned(),
        });
        assert!(
            warning && text.contains("original, which is kept"),
            "{text}"
        );
        let (warning, _) = describe(&RetentionEvent::RemovalFailed {
            policy: "p".to_owned(),
            area: "products",
            path: "x".to_owned(),
            reason: "permission_denied".to_owned(),
        });
        assert!(warning);
    }
}
