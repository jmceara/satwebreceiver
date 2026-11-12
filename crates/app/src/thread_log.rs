// SPDX-License-Identifier: GPL-3.0-or-later

//! Writes the events of the supervised threads (`swr_core::ThreadManager`, task 060) to the log:
//! a priority the system refused (once per role), a panic, a failure, a restart, a thread that
//! gave up. `swr-core` itself does not log; the composition root does it here.

use swr_core::{Service, ServiceError, ShutdownSignal, Subscription, ThreadEvent, ThreadEventKind};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

/// Severity of a log entry for a thread event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// Worth attention, the thread keeps running.
    Warn,
    /// The thread failed.
    Error,
}

/// The severity and text of the log entry for an event; `None` for the routine events (a thread
/// started or finished normally).
#[must_use]
pub fn describe(event: &ThreadEvent) -> Option<(Severity, String)> {
    let thread = format!("thread {} ({})", event.name, event.role.as_str());
    match &event.kind {
        ThreadEventKind::PriorityDenied { reason } => Some((
            Severity::Warn,
            format!(
                "{} threads run without their requested priority: {reason}",
                event.role.as_str()
            ),
        )),
        ThreadEventKind::Panicked { message } => {
            Some((Severity::Error, format!("{thread} panicked: {message}")))
        }
        ThreadEventKind::Failed { message } => {
            Some((Severity::Error, format!("{thread} failed: {message}")))
        }
        ThreadEventKind::Restarting { attempt, backoff } => Some((
            Severity::Warn,
            format!(
                "{thread} restarts (attempt {attempt}) in {} ms",
                backoff.as_millis()
            ),
        )),
        ThreadEventKind::GaveUp => Some((
            Severity::Error,
            format!("{thread} stopped: no restart left"),
        )),
        ThreadEventKind::Started { .. } | ThreadEventKind::Finished => None,
    }
}

/// The service that logs the thread events.
pub struct ThreadLog {
    subscription: Option<Subscription<ThreadEvent>>,
    task: Option<(Handle, JoinHandle<()>)>,
}

impl ThreadLog {
    /// A service that logs what arrives on `subscription`.
    #[must_use]
    pub fn new(subscription: Subscription<ThreadEvent>) -> Self {
        Self {
            subscription: Some(subscription),
            task: None,
        }
    }
}

impl Service for ThreadLog {
    fn name(&self) -> &'static str {
        "thread-log"
    }

    fn start(&mut self, shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        let runtime = Handle::try_current()
            .map_err(|_| ServiceError::new("the thread log must start inside the runtime"))?;
        let subscription = self
            .subscription
            .take()
            .ok_or_else(|| ServiceError::new("the thread log is already started"))?;
        let task = runtime.spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    () = shutdown.wait() => return,
                    delivery = subscription.recv() => {
                        let Some(delivery) = delivery else { return };
                        match describe(&delivery.event) {
                            Some((Severity::Warn, text)) => swr_logging::system!(warn, "{text}"),
                            Some((Severity::Error, text)) => swr_logging::system!(error, "{text}"),
                            None => {}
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
    use std::sync::Arc;
    use std::time::Duration;

    use swr_core::{Applied, ThreadRole};

    use super::*;

    fn event(kind: ThreadEventKind) -> ThreadEvent {
        ThreadEvent {
            id: 1,
            name: Arc::from("swr-acq-1"),
            role: ThreadRole::Acquisition,
            kind,
        }
    }

    #[test]
    fn failures_are_errors_and_a_refused_priority_is_a_warning() {
        let denied = describe(&event(ThreadEventKind::PriorityDenied {
            reason: "permission denied".to_owned(),
        }))
        .unwrap_or_else(|| unreachable!());
        assert_eq!(denied.0, Severity::Warn);
        assert_eq!(
            denied.1,
            "acquisition threads run without their requested priority: permission denied"
        );
        let panicked = describe(&event(ThreadEventKind::Panicked {
            message: "boom".to_owned(),
        }))
        .unwrap_or_else(|| unreachable!());
        assert_eq!(panicked.0, Severity::Error);
        assert!(panicked.1.contains("swr-acq-1"));
        assert_eq!(
            describe(&event(ThreadEventKind::Restarting {
                attempt: 2,
                backoff: Duration::from_millis(500),
            }))
            .map(|d| d.0),
            Some(Severity::Warn)
        );
        assert_eq!(
            describe(&event(ThreadEventKind::GaveUp)).map(|d| d.0),
            Some(Severity::Error)
        );
        assert!(
            describe(&event(ThreadEventKind::Started {
                priority: Applied::NotRequested,
                affinity: Applied::NotRequested,
            }))
            .is_none()
        );
        assert!(describe(&event(ThreadEventKind::Finished)).is_none());
    }
}
