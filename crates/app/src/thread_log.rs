// SPDX-License-Identifier: GPL-3.0-or-later

//! Writes the events of the supervised threads (`swr_core::ThreadManager`, task 060) to the log:
//! a priority the system refused (once per role), a panic, a failure, a restart, a thread that
//! gave up; and the changes of the degradation level (task 059). `swr-core` and `swr-monitor` do
//! not log; the composition root does it here.

use swr_core::{
    DegradationChanged, DegradationLevel, Service, ServiceError, ShutdownSignal, Subscription,
    ThreadEvent, ThreadEventKind,
};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

/// Severity of a log entry for a thread event or a level change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// A return towards normal operation.
    Info,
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
                "{} threads run without their requested priority: {reason}. Reception works, \
                 only with the default priority; to raise it grant the service CAP_SYS_NICE \
                 (systemd AmbientCapabilities=CAP_SYS_NICE) or LimitNICE=-10 \
                 (docs/security/hardening.md#thread-priority); this is logged once per role",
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

/// The severity and text of the log entry for a change of the degradation level: a rise is a
/// warning, a return towards normal is information. The text names the levels and the inputs of
/// the load signal.
#[must_use]
pub fn describe_level(change: DegradationChanged) -> (Severity, String) {
    let input = |value: Option<u8>| value.map_or_else(|| "unknown".to_owned(), |v| format!("{v}%"));
    let text = format!(
        "degradation level {} -> {} (cpu {}, memory {}, processing queues {})",
        change.from.name(),
        change.to.name(),
        input(change.signal.cpu_percent),
        input(change.signal.memory_used_percent),
        input(change.signal.processing_queue_fill_percent),
    );
    let severity = if change.to > change.from && change.to != DegradationLevel::Normal {
        Severity::Warn
    } else {
        Severity::Info
    };
    (severity, text)
}

/// The service that logs the thread events and the degradation level changes.
pub struct ThreadLog {
    subscription: Option<Subscription<ThreadEvent>>,
    levels: Option<Subscription<DegradationChanged>>,
    task: Option<(Handle, JoinHandle<()>)>,
}

impl ThreadLog {
    /// A service that logs what arrives on `subscription` and on `levels`.
    #[must_use]
    pub fn new(
        subscription: Subscription<ThreadEvent>,
        levels: Subscription<DegradationChanged>,
    ) -> Self {
        Self {
            subscription: Some(subscription),
            levels: Some(levels),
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
        let (Some(subscription), Some(levels)) = (self.subscription.take(), self.levels.take())
        else {
            return Err(ServiceError::new("the thread log is already started"));
        };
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
                            Some((Severity::Info, text)) => swr_logging::system!(info, "{text}"),
                            None => {}
                        }
                    }
                    delivery = levels.recv() => {
                        let Some(delivery) = delivery else { return };
                        match describe_level(delivery.event) {
                            (Severity::Warn | Severity::Error, text) => {
                                swr_logging::system!(warn, "{text}");
                            }
                            (Severity::Info, text) => swr_logging::system!(info, "{text}"),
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
    fn a_rising_level_is_a_warning_and_a_recovery_is_information() {
        use swr_core::LoadSignal;
        let change = |from, to| DegradationChanged {
            from,
            to,
            signal: LoadSignal {
                cpu_percent: Some(35),
                memory_used_percent: None,
                processing_queue_fill_percent: Some(100),
            },
        };
        let (severity, text) =
            describe_level(change(DegradationLevel::Normal, DegradationLevel::Critical));
        assert_eq!(severity, Severity::Warn);
        assert_eq!(
            text,
            "degradation level normal -> critical (cpu 35%, memory unknown, processing queues 100%)"
        );
        assert_eq!(
            describe_level(change(DegradationLevel::Critical, DegradationLevel::High)).0,
            Severity::Info
        );
    }

    #[test]
    fn failures_are_errors_and_a_refused_priority_is_a_warning() {
        let denied = describe(&event(ThreadEventKind::PriorityDenied {
            reason: "permission denied".to_owned(),
        }))
        .unwrap_or_else(|| unreachable!());
        assert_eq!(denied.0, Severity::Warn);
        assert!(
            denied.1.starts_with(
                "acquisition threads run without their requested priority: permission denied."
            ),
            "{}",
            denied.1
        );
        // The line says what to do, and says so in one line for the role, not for each thread.
        assert!(denied.1.contains("CAP_SYS_NICE") && denied.1.contains("LimitNICE=-10"));
        assert!(!denied.1.contains('\n'));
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
