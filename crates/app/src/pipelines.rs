// SPDX-License-Identifier: GPL-3.0-or-later

//! Pipelines at the composition root (task 070): the engine knows no device, so this module binds
//! each pipeline's source to a `processing` subscription of its device (queue sized by
//! `processingQueueCapacity`, stream started when needed), and stops every pipeline in the shutdown
//! sequence, after the acquisition (`docs/architecture/threading.md#shutdown-order`). Pipelines are
//! created by the satellite integration (task 168) and the management interface (task 074). The
//! state transitions (task 071) and the rate-limited error notices (task 072) of every pipeline
//! reach the log (`Pipeline` category). Their metrics (task 073) are published at the profile's
//! monitoring interval, stretched by the degradation level, and reach the monitor through
//! `crate::pipeline_metrics`.

use std::sync::Arc;

use swr_core::{
    DegradationState, Parameter, PerformanceProfile, Service, ServiceError, ShutdownSignal,
    Subscription, ThreadManager,
};
use swr_device::{ConnectionError, ConnectionManager, ConsumerClass, DeviceId, SubscriberSpec};
use swr_pipeline::{
    CommandOutcome, DEFAULT_STOP_DEADLINE, ErrorNotice, FailureClass, MetricsPolicy, Pipelines,
    RecoveryPolicy, SourceOpener, State, StatePolicy, Transition,
};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

/// State transitions waiting for the log; a few per start or stop, and the oldest is dropped when
/// the log cannot keep up.
const TRANSITION_QUEUE: usize = 64;

/// Error notices waiting for the log; rate-limited by the engine (a first occurrence, then a
/// summary per interval, per stage and class), and the oldest is dropped when the log cannot
/// keep up.
const NOTICE_QUEUE: usize = 64;

/// Name of a pipeline's subscription in the acquisition status.
pub const SUBSCRIBER: &str = "pipeline";

/// The source of a pipeline fed by `device`: at each start, a `processing` subscription of
/// `capacity` blocks, with the stream started when it is not running.
pub fn source(connections: ConnectionManager, device: String, capacity: usize) -> SourceOpener {
    Box::new(move || {
        let id = DeviceId::parse(&device)
            .ok_or_else(|| Box::new(swr_core::Error::from(ConnectionError::NotListed)))?;
        let receiver = connections
            .subscribe(
                &id,
                &SubscriberSpec::new(SUBSCRIBER, ConsumerClass::Processing, capacity),
            )
            .map_err(|e| Box::new(swr_core::Error::from(e)))?;
        match connections.start_stream(&id) {
            Ok(()) | Err(ConnectionError::StreamBusy) => {}
            Err(error) => return Err(Box::new(swr_core::Error::from(error))),
        }
        Ok(receiver)
    })
}

/// The pipelines of the application: their threads through `threads`, their sources from the
/// connection manager, their metrics snapshots stretched by the degradation level `load`.
pub fn registry(
    connections: &ConnectionManager,
    profile: &PerformanceProfile,
    threads: ThreadManager,
    load: DegradationState,
) -> Pipelines {
    let capacity = profile.count(Parameter::ProcessingQueueCapacity);
    let connections = connections.clone();
    Pipelines::new(
        threads,
        Arc::new(move |device: &str| source(connections.clone(), device.to_owned(), capacity)),
    )
    .with_policy(StatePolicy::from_profile(profile))
    .with_recovery(RecoveryPolicy::from_profile(profile))
    .with_metrics(MetricsPolicy::from_profile(profile), Some(load))
}

/// The severity and text of the log entry of an error notice: the pipeline, the stage, the
/// class, the code and safe message or the counts (never a payload). Data errors, expected with a
/// weak signal, are information; every other class is a warning.
#[must_use]
pub fn describe_notice(notice: &ErrorNotice) -> (Severity, String) {
    let subject = |pipeline: &str, stage: Option<&str>| match stage {
        Some(stage) => format!("pipeline {pipeline} stage {stage}"),
        None => format!("pipeline {pipeline} sink"),
    };
    let severity = |class: FailureClass| {
        if class == FailureClass::Data {
            Severity::Info
        } else {
            Severity::Warn
        }
    };
    match notice {
        ErrorNotice::First {
            pipeline,
            stage,
            class,
            code,
            message,
        } => {
            let mut text = format!(
                "{}: first {class} error",
                subject(pipeline, stage.as_deref())
            );
            if let Some(code) = code {
                text.push(' ');
                text.push_str(code);
            }
            if let Some(message) = message {
                text.push_str(": ");
                text.push_str(message);
            }
            (severity(*class), text)
        }
        ErrorNotice::Summary {
            pipeline,
            stage,
            class,
            count,
            total,
        } => (
            severity(*class),
            format!(
                "{}: {count} more {class} errors ({total} in all)",
                subject(pipeline, stage.as_deref())
            ),
        ),
    }
}

fn log_notice(notice: &ErrorNotice) {
    let (severity, text) = describe_notice(notice);
    match severity {
        Severity::Debug => swr_logging::pipeline!(debug, "{text}"),
        Severity::Info => swr_logging::pipeline!(info, "{text}"),
        Severity::Warn => swr_logging::pipeline!(warn, "{text}"),
        Severity::Error => swr_logging::pipeline!(error, "{text}"),
    }
}

/// Severity of the log entry of a transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    /// A stage's transition.
    Debug,
    /// A pipeline's ordinary transition.
    Info,
    /// The pipeline entered `Warning`.
    Warn,
    /// The pipeline entered `Error`.
    Error,
}

/// The severity and text of the log entry of a transition: the pipeline, the stage, both state
/// names and the reason's code (never a payload).
#[must_use]
pub fn describe(transition: &Transition) -> (Severity, String) {
    let severity = match (&transition.stage, &transition.next) {
        (Some(_), _) => Severity::Debug,
        (None, State::Warning(_)) => Severity::Warn,
        (None, State::Error(_)) => Severity::Error,
        (None, _) => Severity::Info,
    };
    let subject = match &transition.stage {
        Some(stage) => format!("pipeline {} stage {stage}", transition.pipeline),
        None => format!("pipeline {}", transition.pipeline),
    };
    let text = format!(
        "{subject}: {} -> {}",
        transition.previous.name(),
        transition.next
    );
    (severity, text)
}

/// Logs the state transitions and the error notices of every pipeline, and stops every pipeline
/// at shutdown, each within [`DEFAULT_STOP_DEADLINE`], logging how.
pub struct PipelineService {
    pipelines: Pipelines,
    transitions: Option<(Subscription<Transition>, Subscription<ErrorNotice>)>,
    task: Option<(Handle, JoinHandle<()>)>,
}

impl PipelineService {
    /// A service over `pipelines`; subscribes to their transitions and notices at once, so none
    /// is missed.
    #[must_use]
    pub fn new(pipelines: Pipelines) -> Self {
        let transitions = Some((
            pipelines.events().subscribe(TRANSITION_QUEUE),
            pipelines.errors().subscribe(NOTICE_QUEUE),
        ));
        Self {
            pipelines,
            transitions,
            task: None,
        }
    }
}

fn log_transition(transition: &Transition) {
    let (severity, text) = describe(transition);
    let code = transition.next.reason().map_or("", |r| r.code());
    match severity {
        Severity::Debug => swr_logging::pipeline!(debug, code, "{text}"),
        Severity::Info => swr_logging::pipeline!(info, code, "{text}"),
        Severity::Warn => swr_logging::pipeline!(warn, code, "{text}"),
        Severity::Error => swr_logging::pipeline!(error, code, "{text}"),
    }
}

impl Service for PipelineService {
    fn name(&self) -> &'static str {
        "pipelines"
    }

    fn start(&mut self, shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        let runtime = Handle::try_current()
            .map_err(|_| ServiceError::new("the pipeline service must start inside the runtime"))?;
        let (transitions, notices) = self
            .transitions
            .take()
            .ok_or_else(|| ServiceError::new("the pipeline service is already started"))?;
        let task = runtime.spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    () = shutdown.wait() => return,
                    delivery = transitions.recv() => {
                        let Some(delivery) = delivery else { return };
                        if delivery.dropped > 0 {
                            swr_logging::pipeline!(
                                warn,
                                dropped = delivery.dropped,
                                "pipeline state transitions were not logged"
                            );
                        }
                        log_transition(&delivery.event);
                    }
                    delivery = notices.recv() => {
                        let Some(delivery) = delivery else { return };
                        if delivery.dropped > 0 {
                            swr_logging::pipeline!(
                                warn,
                                dropped = delivery.dropped,
                                "pipeline error notices were not logged"
                            );
                        }
                        log_notice(&delivery.event);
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
        for (device, result) in self.pipelines.shutdown_all(DEFAULT_STOP_DEADLINE) {
            match result {
                Ok(CommandOutcome::Stopped(report)) if report.graceful => swr_logging::pipeline!(
                    info,
                    device = device.as_str(),
                    left_in_source = report.left_in_source,
                    "pipeline stopped"
                ),
                Ok(CommandOutcome::Stopped(report)) => swr_logging::pipeline!(
                    warn,
                    device = device.as_str(),
                    discarded = report.discarded,
                    stragglers = report.stragglers.len(),
                    "pipeline stopped after its drain deadline"
                ),
                Ok(_) => {}
                Err(error) => swr_logging::pipeline!(
                    warn,
                    device = device.as_str(),
                    code = error.code(),
                    "pipeline did not stop: {error}"
                ),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use swr_core::{
        EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo, ProfileOverrides,
    };
    use swr_device::{ConnectionSettings, DeviceManager, DiscoverySettings, DriverSource};
    use swr_pipeline::{Command, ExecutionPlan, PlacementPolicy, StageRegistry, StageValues};
    use swr_plugin::{
        CONTRACT_VERSION, CapacityClass, DataKind, Endpoint, LinkCapacity, LinkDescriptor,
        PipelineDescriptor, PortDescriptor, StageDescriptor, Version,
    };

    use super::*;

    fn unconnected() -> ConnectionManager {
        let devices = DeviceManager::new(
            DriverSource::registry(),
            DiscoverySettings::default(),
            EventBus::new(),
        );
        ConnectionManager::new(devices, ConnectionSettings::default(), None)
    }

    #[test]
    fn a_transition_is_logged_with_its_severity_and_without_payload() {
        let transition = |stage: Option<&str>, next: State| Transition {
            pipeline: Arc::from("goes"),
            stage: stage.map(Arc::from),
            sequence: 1,
            previous: State::Running,
            next,
            time: std::time::SystemTime::now(),
        };
        let reason = || swr_pipeline::Reason::new("pipeline.no_input", "pipelines.reason.noInput");
        assert_eq!(
            describe(&transition(None, State::Warning(reason()))),
            (
                Severity::Warn,
                "pipeline goes: Running -> Warning: pipeline.no_input".to_owned()
            )
        );
        assert_eq!(
            describe(&transition(None, State::Error(reason()))).0,
            Severity::Error
        );
        assert_eq!(
            describe(&transition(None, State::Stopped)).0,
            Severity::Info
        );
        let (severity, text) = describe(&transition(Some("sync"), State::Stopped));
        assert_eq!(severity, Severity::Debug);
        assert_eq!(text, "pipeline goes stage sync: Running -> Stopped");
    }

    #[test]
    fn an_error_notice_is_logged_with_its_counts_and_without_payload() {
        let first = ErrorNotice::First {
            pipeline: Arc::from("goes"),
            stage: Some(Arc::from("sync")),
            class: FailureClass::Panic,
            code: Some("pipeline.stage_panicked".to_owned()),
            message: Some("the stage stopped on an internal defect".to_owned()),
        };
        assert_eq!(
            describe_notice(&first),
            (
                Severity::Warn,
                "pipeline goes stage sync: first panic error pipeline.stage_panicked: the stage \
                 stopped on an internal defect"
                    .to_owned()
            )
        );
        let summary = ErrorNotice::Summary {
            pipeline: Arc::from("goes"),
            stage: Some(Arc::from("sync")),
            class: FailureClass::Data,
            count: 120,
            total: 4000,
        };
        assert_eq!(
            describe_notice(&summary),
            (
                Severity::Info,
                "pipeline goes stage sync: 120 more data errors (4000 in all)".to_owned()
            )
        );
        let sink = ErrorNotice::Summary {
            pipeline: Arc::from("goes"),
            stage: None,
            class: FailureClass::Resource,
            count: 3,
            total: 3,
        };
        assert_eq!(
            describe_notice(&sink).1,
            "pipeline goes sink: 3 more resource errors (3 in all)"
        );
    }

    #[test]
    fn an_unknown_device_is_refused_at_start() {
        let mut opener = source(unconnected(), "no device".to_owned(), 4);
        assert!(opener().is_err());
    }

    /// The running pipelines with real devices are tested in `tests/pipeline.rs` (only
    /// `swr-device` may connect a device from a source file of `src/`).
    #[test]
    fn the_registry_binds_the_device_and_the_service_removes_every_pipeline() {
        let platform = Platform::from_description(
            PlatformDescription::from_identification(PlatformInfo::detect(), OsFamily::Linux),
            &ProfileOverrides::new(),
        );
        let pipelines = registry(
            &unconnected(),
            platform.profile(),
            ThreadManager::new(),
            DegradationState::default(),
        );
        let graph = swr_pipeline::validate(&PipelineDescriptor {
            id: "app-registry".to_owned(),
            name: "Registry".to_owned(),
            version: Version::new(1, 0, 0),
            contract_version: CONTRACT_VERSION,
            stages: vec![StageDescriptor {
                id: "convert".to_owned(),
                kind: "engine.convert".to_owned(),
                inputs: vec![PortDescriptor::new("in", DataKind::Iq)],
                outputs: Vec::new(),
            }],
            links: vec![LinkDescriptor::new(
                Endpoint::Source,
                Endpoint::stage("convert", "in"),
                LinkCapacity::Class(CapacityClass::Processing),
            )],
        })
        .unwrap_or_else(|e| panic!("{:?}", e.issues()));
        let instance = swr_pipeline::build(
            &swr_pipeline::BuildRequest {
                graph: &graph,
                values: &StageValues::new(),
                profile: platform.profile(),
                source_rate: 250_000.0,
            },
            &StageRegistry::with_catalog(),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let plan = ExecutionPlan::new(
            &graph,
            platform.profile(),
            PlacementPolicy::from_profile(platform.profile()),
        );
        let controller = pipelines
            .create("simulated:sn:absent", instance, plan, None, None)
            .unwrap_or_else(|e| panic!("{e}"));
        // The source is the device's processing subscription: refused while it is not connected.
        let refused = controller
            .execute_blocking(Command::Start, Duration::from_secs(60))
            .unwrap_err();
        assert_eq!(refused.code(), "pipeline.source_unavailable");
        assert_eq!(pipelines.devices(), ["simulated:sn:absent"]);
        PipelineService::new(pipelines.clone()).stop();
        assert_eq!(pipelines.devices(), Vec::<String>::new());
    }
}
