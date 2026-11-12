// SPDX-License-Identifier: GPL-3.0-or-later

//! Ordered start and bounded, reverse-ordered stop of the services.

use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use swr_core::{Service, ShutdownSignal};

/// A service failed to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartFailure {
    /// Name of the service that failed.
    pub service: &'static str,
    /// Its message.
    pub message: String,
    /// Result of stopping the services started before it.
    pub rollback: StopOutcome,
}

/// How a stop ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopOutcome {
    /// Every started service stopped within the timeout.
    Clean,
    /// The timeout expired while this service was still stopping.
    TimedOut(&'static str),
}

/// Owns the services in startup order.
pub struct Lifecycle {
    services: Vec<Box<dyn Service>>,
    started: usize,
}

enum Progress {
    Stopping(&'static str),
    Done,
}

impl Lifecycle {
    /// Creates the lifecycle with the services in startup order.
    #[must_use]
    pub fn new(services: Vec<Box<dyn Service>>) -> Self {
        Self {
            services,
            started: 0,
        }
    }

    /// Starts the services in order. On the first failure the services already started are
    /// stopped in reverse order (bounded by `rollback_timeout`) and the failure is returned.
    ///
    /// # Errors
    /// Returns the [`StartFailure`] of the first service that did not start.
    pub fn start(
        &mut self,
        shutdown: &ShutdownSignal,
        rollback_timeout: Duration,
    ) -> Result<(), StartFailure> {
        for index in self.started..self.services.len() {
            let Some(service) = self.services.get_mut(index) else {
                break;
            };
            let name = service.name();
            if let Err(error) = service.start(shutdown.clone()) {
                shutdown.trigger();
                let rollback = self.stop_started(rollback_timeout);
                return Err(StartFailure {
                    service: name,
                    message: error.message().to_owned(),
                    rollback,
                });
            }
            self.started = index + 1;
            swr_logging::system!(info, service = name, "service started");
        }
        Ok(())
    }

    /// Stops the started services in reverse order, waiting at most `timeout` in total.
    #[must_use]
    pub fn stop(mut self, timeout: Duration) -> StopOutcome {
        self.stop_started(timeout)
    }

    fn stop_started(&mut self, timeout: Duration) -> StopOutcome {
        let mut to_stop = std::mem::take(&mut self.services);
        to_stop.truncate(self.started);
        self.started = 0;
        let (tx, rx) = mpsc::channel();
        // The worker owns the services. If one never returns, the worker is abandoned and the
        // process exits through the forced-shutdown path.
        let worker = thread::Builder::new()
            .name("swr-shutdown".to_owned())
            .spawn(move || {
                while let Some(mut service) = to_stop.pop() {
                    let name = service.name();
                    if tx.send(Progress::Stopping(name)).is_err() {
                        return;
                    }
                    service.stop();
                }
                let _ = tx.send(Progress::Done);
            });
        if worker.is_err() {
            return StopOutcome::TimedOut("shutdown worker");
        }
        let deadline = Instant::now() + timeout;
        let mut current = "shutdown worker";
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            match rx.recv_timeout(remaining) {
                Ok(Progress::Stopping(name)) => {
                    current = name;
                    swr_logging::system!(info, service = name, "stopping service");
                }
                Ok(Progress::Done) => return StopOutcome::Clean,
                Err(_) => return StopOutcome::TimedOut(current),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use swr_core::ServiceError;

    type Log = Arc<Mutex<Vec<String>>>;

    struct Probe {
        name: &'static str,
        log: Log,
        fail_start: bool,
        stop_delay: Duration,
    }

    impl Probe {
        fn boxed(name: &'static str, log: &Log) -> Box<dyn Service> {
            Box::new(Self {
                name,
                log: Arc::clone(log),
                fail_start: false,
                stop_delay: Duration::ZERO,
            })
        }
    }

    impl Service for Probe {
        fn name(&self) -> &'static str {
            self.name
        }
        fn start(&mut self, _shutdown: ShutdownSignal) -> Result<(), ServiceError> {
            if self.fail_start {
                return Err(ServiceError::new("boom"));
            }
            self.log
                .lock()
                .unwrap()
                .push(format!("start {}", self.name));
            Ok(())
        }
        fn stop(&mut self) {
            thread::sleep(self.stop_delay);
            self.log.lock().unwrap().push(format!("stop {}", self.name));
        }
    }

    const LONG: Duration = Duration::from_secs(5);

    #[test]
    fn starts_in_order_and_stops_in_reverse() {
        let log = Log::default();
        let mut lifecycle = Lifecycle::new(vec![
            Probe::boxed("a", &log),
            Probe::boxed("b", &log),
            Probe::boxed("c", &log),
        ]);
        lifecycle.start(&ShutdownSignal::new(), LONG).unwrap();
        assert_eq!(lifecycle.stop(LONG), StopOutcome::Clean);
        assert_eq!(
            *log.lock().unwrap(),
            [
                "start a", "start b", "start c", "stop c", "stop b", "stop a"
            ]
        );
    }

    #[test]
    fn failed_start_aborts_and_rolls_back_started_services() {
        let log = Log::default();
        let failing = Box::new(Probe {
            name: "b",
            log: Arc::clone(&log),
            fail_start: true,
            stop_delay: Duration::ZERO,
        });
        let mut lifecycle = Lifecycle::new(vec![
            Probe::boxed("a", &log),
            failing,
            Probe::boxed("c", &log),
        ]);
        let shutdown = ShutdownSignal::new();
        let failure = lifecycle.start(&shutdown, LONG).unwrap_err();
        assert_eq!(failure.service, "b");
        assert_eq!(failure.message, "boom");
        assert_eq!(failure.rollback, StopOutcome::Clean);
        assert!(shutdown.is_triggered());
        assert_eq!(*log.lock().unwrap(), ["start a", "stop a"]);
    }

    #[test]
    fn service_that_does_not_stop_hits_the_timeout() {
        let log = Log::default();
        let slow = Box::new(Probe {
            name: "slow",
            log: Arc::clone(&log),
            fail_start: false,
            stop_delay: Duration::from_secs(10),
        });
        let mut lifecycle = Lifecycle::new(vec![Probe::boxed("a", &log), slow]);
        lifecycle.start(&ShutdownSignal::new(), LONG).unwrap();
        let started = Instant::now();
        let outcome = lifecycle.stop(Duration::from_millis(200));
        assert_eq!(outcome, StopOutcome::TimedOut("slow"));
        // Returned at the timeout, long before the service finished stopping.
        assert!(started.elapsed() < Duration::from_secs(8));
    }

    #[test]
    fn empty_lifecycle_stops_cleanly() {
        let mut lifecycle = Lifecycle::new(Vec::new());
        lifecycle.start(&ShutdownSignal::new(), LONG).unwrap();
        assert_eq!(lifecycle.stop(LONG), StopOutcome::Clean);
    }
}
