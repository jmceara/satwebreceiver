// SPDX-License-Identifier: GPL-3.0-or-later

//! Writes the low-space notifications of the storage monitoring to the log, so that a threshold
//! crossing is visible to the operator even when nobody has the dashboard open.

use swr_core::{
    Service, ServiceError, ShutdownSignal, StorageLevel, StorageThresholdCrossed, Subscription,
};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

/// Severity of a log entry for a notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// The volume is back to normal.
    Info,
    /// The warning threshold was crossed.
    Warn,
    /// The error threshold was crossed.
    Error,
}

/// The severity and the text of the log entry for a notification. The text names the mount point
/// and the numbers, nothing else.
#[must_use]
pub fn describe(event: &StorageThresholdCrossed) -> (Severity, String) {
    let severity = match event.to() {
        StorageLevel::Normal => Severity::Info,
        StorageLevel::Warning => Severity::Warn,
        StorageLevel::Error => Severity::Error,
    };
    let text = format!(
        "storage volume {}: {} -> {}, {:.1}% used, {} MiB available",
        event.volume(),
        event.from().name(),
        event.to().name(),
        event.used_percent(),
        event.available_bytes() / (1024 * 1024),
    );
    (severity, text)
}

/// The service that logs the notifications.
pub struct StorageLog {
    subscription: Option<Subscription<StorageThresholdCrossed>>,
    task: Option<(Handle, JoinHandle<()>)>,
}

impl StorageLog {
    /// A service that logs what arrives on `subscription`.
    #[must_use]
    pub fn new(subscription: Subscription<StorageThresholdCrossed>) -> Self {
        Self {
            subscription: Some(subscription),
            task: None,
        }
    }
}

impl Service for StorageLog {
    fn name(&self) -> &'static str {
        "storage-log"
    }

    fn start(&mut self, shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        let runtime = Handle::try_current()
            .map_err(|_| ServiceError::new("the storage log must start inside the runtime"))?;
        let subscription = self
            .subscription
            .take()
            .ok_or_else(|| ServiceError::new("the storage log is already started"))?;
        let task = runtime.spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    () = shutdown.wait() => return,
                    delivery = subscription.recv() => {
                        let Some(delivery) = delivery else { return };
                        let (severity, text) = describe(&delivery.event);
                        match severity {
                            Severity::Info => swr_logging::system!(info, "{text}"),
                            Severity::Warn => swr_logging::system!(warn, "{text}"),
                            Severity::Error => swr_logging::system!(error, "{text}"),
                        }
                    }
                }
            }
        });
        self.task = Some((runtime, task));
        Ok(())
    }

    fn stop(&mut self) {
        if let Some((runtime, task)) = self.task.take() {
            runtime.block_on(async {
                let _ = task.await;
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(from: StorageLevel, to: StorageLevel) -> StorageThresholdCrossed {
        StorageThresholdCrossed::new("/mnt/data", from, to, 91.26, 3 * 1024 * 1024 * 1024)
    }

    #[test]
    fn a_threshold_crossing_is_a_warning_or_an_error_and_a_recovery_is_information() {
        let (severity, text) = describe(&event(StorageLevel::Normal, StorageLevel::Warning));
        assert_eq!(severity, Severity::Warn);
        assert_eq!(
            text,
            "storage volume /mnt/data: normal -> warning, 91.3% used, 3072 MiB available"
        );
        assert_eq!(
            describe(&event(StorageLevel::Warning, StorageLevel::Error)).0,
            Severity::Error
        );
        assert_eq!(
            describe(&event(StorageLevel::Error, StorageLevel::Normal)).0,
            Severity::Info
        );
    }
}
