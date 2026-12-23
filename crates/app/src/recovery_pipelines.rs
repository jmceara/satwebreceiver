// SPDX-License-Identifier: GPL-3.0-or-later

//! The pipeline instances as the first participant of the operating-state contract (task 342):
//! the instances the operator started by hand are started again after an unexpected shutdown,
//! when the resume option allows it ([`crate::recovery`], docs/operations/recovery.md).
//!
//! What the current configuration no longer allows is never started: an instance that is gone,
//! one the plugins cannot run, one the pass gate drives, one whose source is not available. The
//! manager's own refusal is the decision; the report gets a short reason without a path or a
//! host. The restore runs from the recovery service after the autostart and the pass gate have
//! started, and each start runs on its own supervisor: reception never waits for it.

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use swr_config::ConfigManager;
use swr_core::recovery::{IntendedState, OperatingState};
use swr_pipeline::{InstanceError, InstanceManager};

/// Longest wait for the source of an instance to be listed and connected: a receiver can appear
/// a few seconds after the startup (the autostart waits the same way).
const SOURCE_WAIT: Duration = Duration::from_secs(60);
/// Interval of the checks while waiting.
const SOURCE_POLL: Duration = Duration::from_millis(250);

/// What the participant needs from the instances.
pub trait Instances: Send + Sync {
    /// Whether the instance is configured.
    fn exists(&self, name: &str) -> bool;
    /// Whether the pass gate decides when the instance runs.
    fn gated(&self, name: &str) -> bool;
    /// Whether the instance runs or is starting.
    fn running(&self, name: &str) -> bool;
    /// Starts the instance.
    ///
    /// # Errors
    ///
    /// The manager's refusal.
    fn start(&self, name: &str) -> Result<(), InstanceError>;
}

/// The instances of the application: the manager and the configuration the gate is read from.
pub struct ManagedInstances {
    manager: InstanceManager,
    configuration: Arc<ConfigManager>,
}

impl ManagedInstances {
    /// The instances of `manager`; `configuration` tells which of them the pass gate drives.
    #[must_use]
    pub fn new(manager: InstanceManager, configuration: Arc<ConfigManager>) -> Self {
        Self {
            manager,
            configuration,
        }
    }
}

impl Instances for ManagedInstances {
    fn exists(&self, name: &str) -> bool {
        self.manager.view(name).is_ok()
    }

    fn gated(&self, name: &str) -> bool {
        self.configuration
            .snapshot()
            .settings()
            .pipelines
            .instances
            .get(name)
            .is_some_and(|instance| instance.pass_gate.is_some())
    }

    fn running(&self, name: &str) -> bool {
        self.manager.view(name).is_ok_and(|view| {
            matches!(
                view.state,
                swr_pipeline::State::Running
                    | swr_pipeline::State::Warning(_)
                    | swr_pipeline::State::Initializing
            )
        })
    }

    fn start(&self, name: &str) -> Result<(), InstanceError> {
        // The source is opened when it is listed and detected; right after the startup the
        // discovery may not have listed it yet. The restore runs off the startup path, so the
        // wait delays only its own report; past it the start records why the source is not ready.
        let deadline = Instant::now() + SOURCE_WAIT;
        while !self.manager.connect_source(name) && Instant::now() < deadline {
            thread::sleep(SOURCE_POLL);
        }
        self.manager.start(name)
    }
}

/// The `pipelines` participant.
pub struct PipelineStates<I> {
    instances: I,
}

impl<I: Instances> PipelineStates<I> {
    /// The participant over `instances`.
    #[must_use]
    pub fn new(instances: I) -> Self {
        Self { instances }
    }
}

/// The short reason of a refused start, without a path or a host.
fn reason_of(error: &InstanceError) -> String {
    match error.code {
        "pipeline.unknown_instance" => "the instance no longer exists in the configuration",
        "pipeline.instance_invalid" => "the instance cannot be used with the current configuration",
        "pipeline.source_not_ready" => "its source is not available",
        "pipeline.source_in_use" => "its device is owned by another instance",
        "pipeline.source_read_only" => "its device is controlled by another client",
        "pipeline.hardware_insufficient" => "this hardware does not support the instance",
        _ => "the instance did not start",
    }
    .to_owned()
}

impl<I: Instances> OperatingState for PipelineStates<I> {
    fn name(&self) -> &'static str {
        swr_api::OPERATING_STATE_PARTICIPANT
    }

    fn restore(&self, subject: &str, intended: IntendedState) -> Result<(), String> {
        if intended == IntendedState::Stopped {
            // Nothing to do: an instance the operator stopped is not started again, and the
            // autostart may have started it, which is the configuration's own choice.
            return Ok(());
        }
        if !self.instances.exists(subject) {
            return Err("the instance no longer exists in the configuration".to_owned());
        }
        if self.instances.gated(subject) {
            return Err("the pass gate decides when the instance runs".to_owned());
        }
        if self.instances.running(subject) {
            return Ok(());
        }
        self.instances
            .start(subject)
            .map_err(|error| reason_of(&error))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use swr_core::ErrorClass;

    use super::*;

    #[derive(Default)]
    struct Fake {
        configured: Vec<&'static str>,
        gated: Vec<&'static str>,
        running: Mutex<Vec<String>>,
        refuse: Option<&'static str>,
        started: Mutex<Vec<String>>,
    }

    impl Instances for Arc<Fake> {
        fn exists(&self, name: &str) -> bool {
            self.configured.contains(&name)
        }
        fn gated(&self, name: &str) -> bool {
            self.gated.contains(&name)
        }
        fn running(&self, name: &str) -> bool {
            self.running.lock().unwrap().iter().any(|n| n == name)
        }
        fn start(&self, name: &str) -> Result<(), InstanceError> {
            if let Some(code) = self.refuse {
                return Err(InstanceError::new(
                    code,
                    ErrorClass::Conflict,
                    "/secret/path on host-7",
                ));
            }
            self.started.lock().unwrap().push(name.to_owned());
            Ok(())
        }
    }

    fn fake() -> Arc<Fake> {
        Arc::new(Fake {
            configured: vec!["main", "gate", "busy"],
            gated: vec!["gate"],
            running: Mutex::new(vec!["busy".to_owned()]),
            ..Fake::default()
        })
    }

    #[test]
    fn a_running_instance_is_started_and_one_already_running_counts_as_restored() {
        let fake = fake();
        let states = PipelineStates::new(fake.clone());
        assert_eq!(states.name(), "pipelines");
        assert_eq!(states.restore("main", IntendedState::Running), Ok(()));
        assert_eq!(states.restore("busy", IntendedState::Running), Ok(()));
        assert_eq!(*fake.started.lock().unwrap(), ["main"]);
    }

    #[test]
    fn a_stopped_instance_is_left_alone() {
        let fake = fake();
        let states = PipelineStates::new(fake.clone());
        assert_eq!(states.restore("main", IntendedState::Stopped), Ok(()));
        assert_eq!(states.restore("gone", IntendedState::Stopped), Ok(()));
        assert!(fake.started.lock().unwrap().is_empty());
    }

    #[test]
    fn a_removed_or_gated_instance_is_refused_with_its_reason_and_not_started() {
        let fake = fake();
        let states = PipelineStates::new(fake.clone());
        let removed = states.restore("gone", IntendedState::Running).unwrap_err();
        assert!(removed.contains("no longer exists"), "{removed}");
        let gated = states.restore("gate", IntendedState::Running).unwrap_err();
        assert!(gated.contains("pass gate"), "{gated}");
        assert!(fake.started.lock().unwrap().is_empty());
    }

    #[test]
    fn the_refusals_of_the_manager_become_short_reasons_without_paths_or_hosts() {
        for (code, expected) in [
            ("pipeline.instance_invalid", "cannot be used"),
            ("pipeline.source_not_ready", "source is not available"),
            ("pipeline.source_in_use", "owned by another instance"),
            ("pipeline.sink_missing", "did not start"),
        ] {
            let fake = Arc::new(Fake {
                configured: vec!["main"],
                refuse: Some(code),
                ..Fake::default()
            });
            let reason = PipelineStates::new(fake)
                .restore("main", IntendedState::Running)
                .unwrap_err();
            assert!(reason.contains(expected), "{code}: {reason}");
            assert!(!reason.contains("secret") && !reason.contains("host-7"));
        }
    }
}
