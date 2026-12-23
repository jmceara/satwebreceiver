// SPDX-License-Identifier: GPL-3.0-or-later

//! The pipeline instance resources (task 074): list and inspect the instances, start, stop and
//! restart one, change the parameter values. The answers are built here from the types of the
//! instance manager: `swr-pipeline` knows no JSON.
//!
//! A command waits for the supervisor of the pipeline, so it runs in the blocking pool, never on a
//! runtime worker. Nothing here builds a pipeline: the manager does, from the plugin definition.

use std::time::SystemTime;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use swr_core::ChannelEvent;
use swr_core::recovery::IntendedState;
use swr_pipeline::{
    InstanceError, InstanceFailure, InstanceManager, InstanceStage, InstanceView, Reason,
    State as PipelineState, Transition,
};
use swr_plugin::{ParameterKind, ParameterValue};

use crate::error::ApiError;
use crate::json::JsonBody;
use crate::plugins::{Parameter, value as parameter_value};
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};
use crate::ws::PIPELINES_CHANNEL;

/// Path of the instance list.
pub const PIPELINES_PATH: &str = "/api/v1/pipelines";
/// Path of one instance, with its name in the last segment.
pub const PIPELINE_PATH: &str = "/api/v1/pipelines/{name}";
/// Path of the start of one instance.
pub const PIPELINE_START_PATH: &str = "/api/v1/pipelines/{name}/start";
/// Path of the stop of one instance.
pub const PIPELINE_STOP_PATH: &str = "/api/v1/pipelines/{name}/stop";
/// Path of the restart of one instance.
pub const PIPELINE_RESTART_PATH: &str = "/api/v1/pipelines/{name}/restart";
/// Path of the parameter values of one instance.
pub const PIPELINE_PARAMETERS_PATH: &str = "/api/v1/pipelines/{name}/parameters";

/// The participant name of the pipeline instances in the operating-state repository (task 342).
pub const OPERATING_STATE_PARTICIPANT: &str = "pipelines";

/// Longest instance name accepted in a path, in characters.
const MAX_NAME: usize = 64;

fn manager(context: &ApiContext) -> Result<InstanceManager, ApiFailure> {
    context
        .pipelines()
        .cloned()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))
}

fn failure(error: InstanceError) -> ApiFailure {
    ApiFailure::from(swr_core::Error::from(error))
}

fn checked(name: String) -> Result<String, ApiFailure> {
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Err(failure(InstanceError {
            code: "pipeline.unknown_instance",
            class: swr_core::ErrorClass::NotFound,
            message: "No pipeline instance has the requested name.".to_owned(),
        }));
    }
    Ok(name)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReasonBody {
    code: String,
    key: &'static str,
    stage: Option<String>,
    attempt: Option<u32>,
}

impl From<&Reason> for ReasonBody {
    fn from(reason: &Reason) -> Self {
        Self {
            code: reason.code().to_owned(),
            key: reason.key(),
            stage: reason.stage().map(str::to_owned),
            attempt: reason.attempt(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StateBody {
    name: &'static str,
    reason: Option<ReasonBody>,
    since: String,
}

fn state_body(state: &PipelineState, since: SystemTime) -> StateBody {
    StateBody {
        name: state.name(),
        reason: state.reason().map(ReasonBody::from),
        since: format_time(since),
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct FailureBody {
    code: String,
    message: String,
    time: String,
}

impl From<&InstanceFailure> for FailureBody {
    fn from(failure: &InstanceFailure) -> Self {
        Self {
            code: failure.code.clone(),
            message: failure.message.clone(),
            time: format_time(failure.time),
        }
    }
}

/// One instance as the list shows it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Summary {
    name: String,
    plugin: String,
    pipeline: String,
    source: String,
    satellite: Option<String>,
    autostart: bool,
    state: StateBody,
    last_error: Option<FailureBody>,
    /// Task 232, additive to v1: the saved definition differs from the one in effect (or the
    /// instance is no longer saved) and applies when the instance stops or restarts.
    restart_needed: bool,
}

fn summary(view: &InstanceView) -> Summary {
    Summary {
        name: view.spec.name.clone(),
        plugin: view.spec.plugin.clone(),
        pipeline: view.spec.pipeline.clone(),
        source: view.spec.source.clone(),
        satellite: view.spec.satellite.clone(),
        autostart: view.spec.autostart,
        state: state_body(&view.state, view.since),
        last_error: view.last_error.as_ref().map(FailureBody::from),
        restart_needed: view.restart_needed,
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ListBody {
    instances: Vec<Summary>,
}

/// `GET /api/v1/pipelines`: every configured instance with its state. An empty list is a valid
/// answer: no instance is configured.
pub(crate) async fn list(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    let manager = manager(&context)?;
    let body = ListBody {
        instances: manager.views().iter().map(summary).collect(),
    };
    Ok(json_response(StatusCode::OK, &body))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ParameterBody {
    #[serde(flatten)]
    descriptor: Parameter,
    value: Value,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StageBody {
    id: String,
    kind: String,
    name: Option<String>,
    version: Option<String>,
    state: Option<StateBody>,
    parameters: Vec<ParameterBody>,
}

fn stage_body(view: &InstanceView, stage: &InstanceStage) -> StageBody {
    let current = view
        .stage_states
        .iter()
        .find(|s| &*s.id == stage.id.as_str())
        .map(|s| state_body(&s.state, s.since));
    StageBody {
        id: stage.id.clone(),
        kind: stage.kind.clone(),
        name: stage.name.clone(),
        version: stage.version.map(|v| v.to_string()),
        state: current,
        parameters: stage
            .parameters
            .iter()
            .map(|p| ParameterBody {
                descriptor: Parameter::from(&p.descriptor),
                value: parameter_value(&p.value),
            })
            .collect(),
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TransitionBody {
    sequence: u64,
    stage: Option<String>,
    previous: &'static str,
    next: &'static str,
    reason: Option<ReasonBody>,
    time: String,
}

impl From<&Transition> for TransitionBody {
    fn from(transition: &Transition) -> Self {
        Self {
            sequence: transition.sequence,
            stage: transition.stage.as_deref().map(str::to_owned),
            previous: transition.previous.name(),
            next: transition.next.name(),
            reason: transition.next.reason().map(ReasonBody::from),
            time: format_time(transition.time),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DetailBody {
    #[serde(flatten)]
    summary: Summary,
    stages: Vec<StageBody>,
    history: Vec<TransitionBody>,
}

fn detail_of(view: &InstanceView) -> DetailBody {
    DetailBody {
        summary: summary(view),
        stages: view.stages.iter().map(|s| stage_body(view, s)).collect(),
        history: view.history.iter().map(TransitionBody::from).collect(),
    }
}

/// `GET /api/v1/pipelines/{name}`: the instance with its stages, parameters and current values,
/// the state history of its run and its last error. `404 pipeline.unknown_instance`.
pub(crate) async fn detail(
    State(context): State<ApiContext>,
    Path(name): Path<String>,
) -> Result<Response, ApiFailure> {
    let manager = manager(&context)?;
    let view = manager.view(&checked(name)?).map_err(failure)?;
    Ok(json_response(StatusCode::OK, &detail_of(&view)))
}

/// What a command answers: the instance after it.
async fn command(
    context: ApiContext,
    name: String,
    intended: IntendedState,
    run: impl FnOnce(&InstanceManager, &str) -> Result<(), InstanceError> + Send + 'static,
) -> Result<Response, ApiFailure> {
    let manager = manager(&context)?;
    let name = checked(name)?;
    let worker = manager.clone();
    let target = name.clone();
    let result = tokio::task::spawn_blocking(move || run(&worker, &target))
        .await
        .map_err(|_| ApiFailure::api(ApiError::Internal))?;
    // A failed start leaves the instance in `Error` with its reason: that view is the answer's
    // context, and the failure itself is the answer.
    result.map_err(failure)?;
    // The operator's own command is the intended state the recovery after an unexpected shutdown
    // restores (task 342); the autostart and the pass gate never come through here.
    if let Some(recovery) = context.recovery() {
        recovery
            .record_intent(OPERATING_STATE_PARTICIPANT, name.clone(), intended)
            .await;
    }
    let view = manager.view(&name).map_err(failure)?;
    Ok(json_response(StatusCode::OK, &detail_of(&view)))
}

/// `POST /api/v1/pipelines/{name}/start`: the instance after the start. Errors:
/// `pipeline.unknown_instance`, `pipeline.instance_invalid`, `pipeline.source_not_ready`,
/// `pipeline.source_in_use` (names the instance that holds the source), the build and start
/// errors.
pub(crate) async fn start(
    State(context): State<ApiContext>,
    Path(name): Path<String>,
) -> Result<Response, ApiFailure> {
    command(
        context,
        name,
        IntendedState::Running,
        InstanceManager::start,
    )
    .await
}

/// `POST /api/v1/pipelines/{name}/stop`: the instance after the stop.
pub(crate) async fn stop(
    State(context): State<ApiContext>,
    Path(name): Path<String>,
) -> Result<Response, ApiFailure> {
    command(context, name, IntendedState::Stopped, InstanceManager::stop).await
}

/// `POST /api/v1/pipelines/{name}/restart`: the instance after a stop and a start.
pub(crate) async fn restart(
    State(context): State<ApiContext>,
    Path(name): Path<String>,
) -> Result<Response, ApiFailure> {
    command(
        context,
        name,
        IntendedState::Running,
        InstanceManager::restart,
    )
    .await
}

/// One value to change.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Change {
    stage: String,
    key: String,
    value: Value,
}

/// Body of a parameter change: at most this many values at once.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ChangesRequest {
    changes: Vec<Change>,
}

/// Most values one request changes.
const MAX_CHANGES: usize = 64;

/// The value as the descriptor's kind takes it: a whole number is accepted for a real parameter.
fn typed(kind: Option<&ParameterKind>, value: &Value) -> Option<ParameterValue> {
    match value {
        Value::Bool(b) => Some(ParameterValue::Bool(*b)),
        Value::String(s) => Some(ParameterValue::Text(s.clone())),
        Value::Number(n) => match kind {
            Some(ParameterKind::Float { .. }) => n.as_f64().map(ParameterValue::Float),
            _ => n
                .as_i64()
                .map(ParameterValue::Integer)
                .or_else(|| n.as_f64().map(ParameterValue::Float)),
        },
        _ => None,
    }
}

/// `PUT /api/v1/pipelines/{name}/parameters` with `{"changes": [{"stage", "key", "value"}]}`: the
/// instance after the change. Every value is checked first and nothing changes when one is
/// refused. A running instance takes only live parameters (`pipeline.restart_required`
/// otherwise). The values are saved to the configuration.
pub(crate) async fn set_parameters(
    State(context): State<ApiContext>,
    Path(name): Path<String>,
    JsonBody(request): JsonBody<ChangesRequest>,
) -> Result<Response, ApiFailure> {
    let manager = manager(&context)?;
    let name = checked(name)?;
    if request.changes.is_empty() || request.changes.len() > MAX_CHANGES {
        return Err(ApiFailure::api(ApiError::MalformedBody));
    }
    let view = manager.view(&name).map_err(failure)?;
    let mut changes = Vec::with_capacity(request.changes.len());
    for change in request.changes {
        let kind = view
            .stages
            .iter()
            .find(|s| s.id == change.stage)
            .and_then(|s| s.parameters.iter().find(|p| p.descriptor.key == change.key))
            .map(|p| &p.descriptor.kind);
        let value =
            typed(kind, &change.value).ok_or_else(|| ApiFailure::api(ApiError::MalformedBody))?;
        changes.push((change.stage, change.key, value));
    }
    let worker = manager.clone();
    let target = name.clone();
    tokio::task::spawn_blocking(move || worker.set_parameters(&target, &changes))
        .await
        .map_err(|_| ApiFailure::api(ApiError::Internal))?
        .map_err(failure)?;
    let view = manager.view(&name).map_err(failure)?;
    Ok(json_response(StatusCode::OK, &detail_of(&view)))
}

/// Publishes `pipelines.state` until `shutdown` triggers: the list of instances with their
/// states, after each change of an instance and each state transition of a pipeline. Several
/// changes within the interface update interval become one message; the channel is state-like
/// (`Latest`).
pub(crate) async fn publish(context: ApiContext, shutdown: swr_core::ShutdownSignal) {
    let Some(manager) = context.pipelines().cloned() else {
        return;
    };
    let changes = manager.changes().subscribe(16);
    let transitions = manager.transitions().subscribe(64);
    let min_gap = context.interface_update_interval();
    loop {
        publish_once(&context, &manager);
        let published = std::time::Instant::now();
        tokio::select! {
            biased;
            () = shutdown.wait() => return,
            delivery = changes.recv() => if delivery.is_none() { return },
            delivery = transitions.recv() => if delivery.is_none() { return },
        }
        let wait = min_gap.saturating_sub(published.elapsed());
        tokio::select! {
            biased;
            () = shutdown.wait() => return,
            () = tokio::time::sleep(wait) => {}
        }
    }
}

fn publish_once(context: &ApiContext, manager: &InstanceManager) {
    let body = ListBody {
        instances: manager.views().iter().map(summary).collect(),
    };
    if let Ok(data) = serde_json::to_string(&body) {
        context.event_bus().publish(ChannelEvent::new(
            PIPELINES_CHANNEL,
            SystemTime::now(),
            data,
        ));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, UNIX_EPOCH};

    use swr_core::{
        BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
        ProfileOverrides, ShutdownSignal, StandardState, ThreadManager,
    };
    use swr_pipeline::{InstanceSpec, Pipelines, StageRegistry, StageValues};
    use swr_plugin::PluginRegistry;

    use super::*;
    use crate::access::AccessPolicy;
    use crate::assets::{Asset, AssetSource};
    use crate::system::SystemStatus;

    struct NoAssets;

    impl AssetSource for NoAssets {
        fn get(&self, _name: &str) -> Option<Asset> {
            None
        }
    }

    fn platform() -> Platform {
        Platform::from_description(
            PlatformDescription::from_identification(
                PlatformInfo::new(None, None, "x86_64", None),
                OsFamily::Linux,
            ),
            &ProfileOverrides::new(),
        )
    }

    /// The channel carries the list of instances, first on subscription and again after each
    /// change of an instance.
    #[tokio::test]
    async fn the_pipeline_channel_publishes_the_instances_after_each_change() {
        let bus = EventBus::new();
        let manager = InstanceManager::new(
            Arc::new(PluginRegistry::empty()),
            StageRegistry::with_catalog(),
            platform().profile().clone(),
            Pipelines::new(
                ThreadManager::new(),
                Arc::new(|_: &str| {
                    Box::new(|| {
                        Err(Box::new(swr_core::Error::from(InstanceError {
                            code: "pipeline.source_not_ready",
                            class: swr_core::ErrorClass::TemporarilyUnavailable,
                            message: "unused".to_owned(),
                        })))
                    })
                }),
            ),
            Arc::new(|_: &str| None),
        );
        manager
            .add(InstanceSpec {
                name: "main".to_owned(),
                plugin: "absent".to_owned(),
                pipeline: "p".to_owned(),
                source: "file:sn:x".to_owned(),
                satellite: None,
                parameters: StageValues::new(),
                autostart: false,
            })
            .unwrap();
        let context = ApiContext::new(
            BuildInfo::new("0.1.0", 1, "abc1234", BuildKind::Local, None),
            platform(),
            SystemStatus::new(StandardState::Running, UNIX_EPOCH),
            UNIX_EPOCH,
            Arc::new(NoAssets),
            AccessPolicy::loopback(),
            bus.clone(),
        )
        .with_pipelines(manager.clone());
        let events = bus.subscribe(16);
        let shutdown = ShutdownSignal::new();
        let task = tokio::spawn(publish(context, shutdown.clone()));

        let first = tokio::time::timeout(Duration::from_secs(60), events.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(first.event.channel(), PIPELINES_CHANNEL);
        let body: Value = serde_json::from_str(first.event.data()).unwrap();
        assert_eq!(body["instances"][0]["name"], "main");
        assert_eq!(body["instances"][0]["state"]["name"], "Error");

        // A refused start is still a change: the list is published again.
        assert!(manager.start("main").is_err());
        let second = tokio::time::timeout(Duration::from_secs(60), events.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(second.event.channel(), PIPELINES_CHANNEL);
        shutdown.trigger();
        let _ = tokio::time::timeout(Duration::from_secs(60), task)
            .await
            .unwrap();
    }
}
