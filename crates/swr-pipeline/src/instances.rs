// SPDX-License-Identifier: GPL-3.0-or-later

//! The pipeline instances of the station (task 074): one manager owns the life of every
//! configured instance. An instance names a plugin, one of its pipelines, a source, a satellite
//! profile and the parameter values; it is built when it starts (the source rate is then known),
//! runs under a supervisor of the [`Pipelines`] registry, and is removed from it when it stops, so
//! that the device is free for another instance. The API and the autostart both go through this
//! manager. It knows no JSON, no configuration file and no device: the composition root injects
//! the sample rate of a source and the persistence of changed values.
//!
//! A saved list of instances is applied without a restart (task 232, ADR-023): see
//! [`InstanceManager::reconcile`]. An instance under a supervisor is never touched by it.

mod diff;

pub use diff::{InstanceDiff, diff_instances};

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use swr_core::{ErrorClass, EventBus, PerformanceProfile};
use swr_plugin::{ParameterValue, PipelineDescriptor, PluginInfo, PluginRegistry, check_value};

use crate::build::{
    BuildRequest, ChangeError, ParameterView, StageRegistry, StageValues, StageView, build,
};
use crate::run::{
    Command, CommandOutcome, Controller, DEFAULT_STOP_DEADLINE, ExecutionPlan, Pipelines,
    PlacementPolicy, ProductSink, SetupError,
};
use crate::state::{Reason, StageState, State, Transition, reasons};
use crate::validate::validate;

/// How long a start may take to complete (opening the source and the threads).
pub const START_TIMEOUT: Duration = Duration::from_secs(60);

/// Most instances the manager holds (the limit of the configuration).
pub const MAX_INSTANCES: usize = 32;

/// The sample rate of the source `device` (its device identifier), when it is connected and
/// configured; `None` otherwise.
pub type RateProbe = Arc<dyn Fn(&str) -> Option<f64> + Send + Sync>;

/// Opens the source `device` when it is listed and not connected, so that an instance that needs
/// it can start without a restart of the application (task 234). It returns whether the source is
/// now connected and configured. The composition root decides what opening means.
pub type SourceConnector = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// Stores the parameter values of instance `name` (the composition root writes them to the
/// configuration). The text of an error is safe to show.
pub type ValuesSink = Arc<dyn Fn(&str, &StageValues) -> Result<(), String> + Send + Sync>;

/// Gives the product sink of an instance whose pipeline ends at the sink (task 168): the
/// composition root decides where products go. Called at each build of the instance.
pub type SinkFactory =
    Arc<dyn Fn(&InstanceSpec) -> Result<Box<dyn ProductSink>, InstanceError> + Send + Sync>;

/// Prepares the source of an instance before it is built (task 168): the composition root checks
/// the receiver against the requirements of the plugin and tunes it from the satellite profile.
/// A refusal of class `Unsupported` leaves the instance in the `Unsupported` state.
pub type SourcePreparer =
    Arc<dyn Fn(&InstanceSpec, &PluginInfo) -> Result<(), InstanceError> + Send + Sync>;

/// What defines one instance.
#[derive(Clone, Debug, PartialEq)]
pub struct InstanceSpec {
    /// Name of the instance.
    pub name: String,
    /// Plugin identifier.
    pub plugin: String,
    /// Pipeline identifier of the plugin.
    pub pipeline: String,
    /// Device identifier of the source (an IQ file is `file:sn:<name>`).
    pub source: String,
    /// Satellite profile identifier, when the pipeline serves one.
    pub satellite: Option<String>,
    /// Parameter values by stage and key; a value not given takes the descriptor's default.
    pub parameters: StageValues,
    /// Start with the application.
    pub autostart: bool,
}

/// The last failure of an instance: a start that did not complete, or a definition that cannot be
/// built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstanceFailure {
    /// Stable code.
    pub code: String,
    /// Safe message.
    pub message: String,
    /// When it happened.
    pub time: SystemTime,
}

/// A refused or failed command of the manager.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstanceError {
    /// Stable code, `pipeline.*`.
    pub code: &'static str,
    /// Class.
    pub class: ErrorClass,
    /// Safe message.
    pub message: String,
}

impl InstanceError {
    /// An error with a stable code, its class and a message safe to show.
    #[must_use]
    pub fn new(code: &'static str, class: ErrorClass, message: impl Into<String>) -> Self {
        Self {
            code,
            class,
            message: message.into(),
        }
    }

    fn unknown(name: &str) -> Self {
        Self::new(
            "pipeline.unknown_instance",
            ErrorClass::NotFound,
            format!("No pipeline instance is named `{name}`."),
        )
    }
}

impl std::fmt::Display for InstanceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for InstanceError {}

impl From<InstanceError> for swr_core::Error {
    fn from(error: InstanceError) -> Self {
        swr_core::Error::new("pipeline", error.code, error.class, error.message)
    }
}

/// An instance changed: started, stopped, failed, or its parameters changed. State transitions of
/// the supervisors have their own bus ([`InstanceManager::transitions`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstanceChange {
    /// The instance.
    pub name: String,
}

/// A stage of an instance with its parameters and their current values. `name`, `version` and
/// `contract` are the stage's own and are known once the instance was built (a start); before
/// that only the identifier, the kind and the parameter descriptors are.
#[derive(Clone, Debug, PartialEq)]
pub struct InstanceStage {
    /// Identifier in the pipeline.
    pub id: String,
    /// Stage kind.
    pub kind: String,
    /// Name, once built.
    pub name: Option<String>,
    /// Version of the stage, once built.
    pub version: Option<swr_plugin::Version>,
    /// Parameters with their current values.
    pub parameters: Vec<ParameterView>,
}

impl From<StageView> for InstanceStage {
    fn from(view: StageView) -> Self {
        Self {
            id: view.id,
            kind: view.kind,
            name: Some(view.name),
            version: Some(view.version),
            parameters: view.parameters,
        }
    }
}

/// Everything the API shows of one instance.
#[derive(Clone, Debug)]
pub struct InstanceView {
    /// The definition.
    pub spec: InstanceSpec,
    /// The state of the pipeline.
    pub state: State,
    /// Since when.
    pub since: SystemTime,
    /// The state of each stage, in execution order (empty while no run was built).
    pub stage_states: Vec<StageState>,
    /// The stages with their parameters and current values (empty when the definition cannot be
    /// built).
    pub stages: Vec<InstanceStage>,
    /// The last failure, if any.
    pub last_error: Option<InstanceFailure>,
    /// The state history of the current or the last run, oldest first.
    pub history: Vec<Transition>,
    /// The saved definition differs from the one in effect (or the instance is no longer saved)
    /// and the instance is under a supervisor: the saved one applies when it stops (task 232).
    /// `spec` is the definition in effect.
    pub restart_needed: bool,
}

/// What a reconciliation did ([`InstanceManager::reconcile`]); every list is sorted by name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reconciliation {
    /// The difference between the registered and the saved instances.
    pub diff: InstanceDiff,
    /// Changed or removed instances under a supervisor, left as they are and marked
    /// `restart_needed`.
    pub deferred: Vec<String>,
    /// Added instances with `autostart`: the caller starts them once their source is ready.
    pub autostart: Vec<String>,
    /// Added instances the manager refused (`pipeline.too_many_instances`).
    pub refused: Vec<(String, InstanceError)>,
}

/// A saved definition that waits for its instance to stop.
#[derive(Clone, Debug, PartialEq)]
enum Pending {
    /// The instance was saved with this definition.
    Change(InstanceSpec),
    /// The instance is no longer saved.
    Removal,
}

struct Entry {
    spec: InstanceSpec,
    controller: Option<Controller>,
    /// The state when there is no controller: `Available` (never started), `Stopped`, or `Error`.
    idle: (State, SystemTime),
    inventory: Vec<InstanceStage>,
    history: Vec<Transition>,
    last_error: Option<InstanceFailure>,
    /// What applies when the supervisor is removed (task 232).
    pending: Option<Pending>,
}

impl Entry {
    /// Forgets a pending change that equals the definition in effect.
    fn settle(&mut self) {
        if matches!(&self.pending, Some(Pending::Change(spec)) if *spec == self.spec) {
            self.pending = None;
        }
    }
}

struct Shared {
    plugins: Arc<PluginRegistry>,
    stages: StageRegistry,
    profile: PerformanceProfile,
    pipelines: Pipelines,
    rate: RateProbe,
    persist: Option<ValuesSink>,
    sinks: Option<SinkFactory>,
    prepare: Option<SourcePreparer>,
    connect: Option<SourceConnector>,
    entries: Mutex<BTreeMap<String, Entry>>,
    changes: EventBus<InstanceChange>,
}

/// The pipeline instances. Cloning shares them.
#[derive(Clone)]
pub struct InstanceManager {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for InstanceManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.names()).finish()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn too_many() -> InstanceError {
    InstanceError::new(
        "pipeline.too_many_instances",
        ErrorClass::ResourceLimitExceeded,
        "The number of pipeline instances is at its limit.",
    )
}

fn failure(code: &str, message: &str) -> InstanceFailure {
    InstanceFailure {
        code: code.to_owned(),
        message: message.to_owned(),
        time: SystemTime::now(),
    }
}

impl InstanceManager {
    /// A manager over `pipelines`: definitions come from `plugins`, stage factories from
    /// `stages`, the machine from `profile`, the sample rate of a source from `rate`.
    #[must_use]
    pub fn new(
        plugins: Arc<PluginRegistry>,
        stages: StageRegistry,
        profile: PerformanceProfile,
        pipelines: Pipelines,
        rate: RateProbe,
    ) -> Self {
        Self {
            shared: Arc::new(Shared {
                plugins,
                stages,
                profile,
                pipelines,
                rate,
                persist: None,
                sinks: None,
                prepare: None,
                connect: None,
                entries: Mutex::new(BTreeMap::new()),
                changes: EventBus::new(),
            }),
        }
    }

    /// The same manager that stores changed parameter values through `sink`. Call before the
    /// manager is shared.
    #[must_use]
    pub fn with_persistence(mut self, sink: ValuesSink) -> Self {
        if let Some(shared) = Arc::get_mut(&mut self.shared) {
            shared.persist = Some(sink);
        }
        self
    }

    /// The same manager whose instances deliver their products to the sinks of `sinks`. Without
    /// it a pipeline that ends at the product sink is refused (`pipeline.sink_missing`). Call
    /// before the manager is shared.
    #[must_use]
    pub fn with_sinks(mut self, sinks: SinkFactory) -> Self {
        if let Some(shared) = Arc::get_mut(&mut self.shared) {
            shared.sinks = Some(sinks);
        }
        self
    }

    /// The same manager that prepares the source of an instance through `prepare` before each
    /// build. Call before the manager is shared.
    #[must_use]
    pub fn with_source_preparer(mut self, prepare: SourcePreparer) -> Self {
        if let Some(shared) = Arc::get_mut(&mut self.shared) {
            shared.prepare = Some(prepare);
        }
        self
    }

    /// The same manager that opens the source of an instance through `open` when a start finds it
    /// listed but not connected. Call before the manager is shared.
    #[must_use]
    pub fn with_source_connector(mut self, open: SourceConnector) -> Self {
        if let Some(shared) = Arc::get_mut(&mut self.shared) {
            shared.connect = Some(open);
        }
        self
    }

    /// The bus of instance changes (the API subscribes).
    #[must_use]
    pub fn changes(&self) -> EventBus<InstanceChange> {
        self.shared.changes.clone()
    }

    /// The bus of the state transitions of every pipeline (the API subscribes).
    #[must_use]
    pub fn transitions(&self) -> EventBus<Transition> {
        self.shared.pipelines.events()
    }

    fn publish(&self, name: &str) {
        self.shared.changes.publish(InstanceChange {
            name: name.to_owned(),
        });
    }

    /// Adds an instance, not started. A definition the plugins do not support is kept in the
    /// `Error` state with its reason: the operator sees why, and the application keeps running. The
    /// check is what a start would meet first: the plugin, the pipeline and the parameter
    /// descriptors.
    ///
    /// # Errors
    ///
    /// `pipeline.instance_exists` when the name is taken; `pipeline.too_many_instances`.
    pub fn add(&self, mut spec: InstanceSpec) -> Result<(), InstanceError> {
        self.coerce(&mut spec);
        let mut entries = lock(&self.shared.entries);
        if entries.contains_key(&spec.name) {
            return Err(InstanceError::new(
                "pipeline.instance_exists",
                ErrorClass::Conflict,
                format!("A pipeline instance named `{}` exists already.", spec.name),
            ));
        }
        if entries.len() >= MAX_INSTANCES {
            return Err(too_many());
        }
        let entry = self.entry_of(spec);
        entries.insert(entry.spec.name.clone(), entry);
        Ok(())
    }

    /// A registered, idle entry for `spec` (already coerced): `Available`, or `Error` with the
    /// reason when the definition cannot be built.
    fn entry_of(&self, spec: InstanceSpec) -> Entry {
        let (idle, last_error, inventory) = match self.check(&spec) {
            Ok(inventory) => ((State::Available, SystemTime::now()), None, inventory),
            Err(error) => (
                (
                    State::Error(Reason::new(error.code, reasons::BUILD_FAILED_KEY)),
                    SystemTime::now(),
                ),
                Some(failure(error.code, &error.message)),
                Vec::new(),
            ),
        };
        Entry {
            spec,
            controller: None,
            idle,
            inventory,
            history: Vec::new(),
            last_error,
            pending: None,
        }
    }

    /// Applies a saved list of instances without a restart (task 232, ADR-023). Added instances
    /// are registered; changed instances without a supervisor are registered again with the
    /// saved definition; removed instances without a supervisor are unregistered. An instance
    /// under a supervisor (running, recovering, or ended by a failure) is never stopped or
    /// changed: it keeps its definition and is marked `restart_needed`, and the saved one applies
    /// when it stops (a stop, a restart, or a start after a failure). Saving the definition in
    /// effect again clears the mark. Nothing is started here: the caller starts the added
    /// instances listed in `autostart`. A change is published for every instance touched.
    #[must_use]
    pub fn reconcile(&self, saved: Vec<InstanceSpec>) -> Reconciliation {
        let saved: BTreeMap<String, InstanceSpec> = saved
            .into_iter()
            .map(|mut spec| {
                self.coerce(&mut spec);
                (spec.name.clone(), spec)
            })
            .collect();
        let mut report = Reconciliation::default();
        let mut touched = Vec::new();
        {
            let mut entries = lock(&self.shared.entries);
            let registered: Vec<InstanceSpec> = entries.values().map(|e| e.spec.clone()).collect();
            let listed: Vec<InstanceSpec> = saved.values().cloned().collect();
            report.diff = diff_instances(&registered, &listed);
            // Removals first, so that their room is free for the additions.
            for name in &report.diff.removed {
                let Some(entry) = entries.get_mut(name) else {
                    continue;
                };
                if entry.controller.is_some() {
                    entry.pending = Some(Pending::Removal);
                    report.deferred.push(name.clone());
                } else {
                    entries.remove(name);
                }
                touched.push(name.clone());
            }
            for name in &report.diff.changed {
                let (Some(entry), Some(spec)) = (entries.get_mut(name), saved.get(name)) else {
                    continue;
                };
                if entry.controller.is_some() {
                    entry.pending = Some(Pending::Change(spec.clone()));
                    report.deferred.push(name.clone());
                } else {
                    *entry = self.entry_of(spec.clone());
                }
                touched.push(name.clone());
            }
            for name in &report.diff.unchanged {
                if let Some(entry) = entries.get_mut(name)
                    && entry.pending.take().is_some()
                {
                    touched.push(name.clone());
                }
            }
            for name in &report.diff.added {
                let Some(spec) = saved.get(name) else {
                    continue;
                };
                if entries.len() >= MAX_INSTANCES {
                    report.refused.push((name.clone(), too_many()));
                    continue;
                }
                if spec.autostart {
                    report.autostart.push(name.clone());
                }
                entries.insert(name.clone(), self.entry_of(spec.clone()));
                touched.push(name.clone());
            }
        }
        report.deferred.sort();
        for name in &touched {
            self.publish(name);
        }
        report
    }

    /// A whole number given for a real parameter (`31` for `31.0`, as a person writes it in a
    /// file) becomes a real number, so that the value matches the descriptor's kind.
    fn coerce(&self, spec: &mut InstanceSpec) {
        let Ok(definition) = self.definition(spec) else {
            return;
        };
        let Ok(graph) = validate(&definition) else {
            return;
        };
        for (stage, values) in &mut spec.parameters {
            let Some((_, node)) = graph.stage(stage) else {
                continue;
            };
            let Some(factory) = self.shared.stages.factory(node.kind.as_str()) else {
                continue;
            };
            for (key, value) in values.iter_mut() {
                let real = factory.parameters().iter().any(|d| {
                    d.key == *key && matches!(d.kind, swr_plugin::ParameterKind::Float { .. })
                });
                #[allow(clippy::cast_precision_loss)] // a whole number in a real parameter's range
                if let (true, ParameterValue::Integer(n)) = (real, &*value) {
                    *value = ParameterValue::Float(*n as f64);
                }
            }
        }
    }

    /// Whether the source of instance `name` is connected and configured, so that a start can
    /// build the instance. `false` for an unknown instance.
    #[must_use]
    pub fn source_ready(&self, name: &str) -> bool {
        let source = lock(&self.shared.entries)
            .get(name)
            .map(|entry| entry.spec.source.clone());
        source.is_some_and(|source| (self.shared.rate)(&source).is_some())
    }

    /// Opens the source of instance `name` when it is listed and not connected (the connector of the
    /// composition root), and tells whether it is now connected and configured. `false` for an
    /// unknown instance or without a connector, unless the source was ready already.
    #[must_use]
    pub fn connect_source(&self, name: &str) -> bool {
        let source = lock(&self.shared.entries)
            .get(name)
            .map(|entry| entry.spec.source.clone());
        source.is_some_and(|source| self.source_rate(&source).is_some())
    }

    /// The sample rate of `source`; a source that is not ready is opened first, when the manager
    /// has a connector.
    fn source_rate(&self, source: &str) -> Option<f64> {
        if let Some(rate) = (self.shared.rate)(source) {
            return Some(rate);
        }
        let open = self.shared.connect.as_ref()?;
        open(source);
        (self.shared.rate)(source)
    }

    /// The parameter descriptors of the stage factory of `kind`; `None` when no factory is
    /// registered for it. They are what a new instance of a pipeline accepts for that stage.
    #[must_use]
    pub fn stage_parameters(&self, kind: &str) -> Option<&[swr_plugin::ParameterDescriptor]> {
        self.shared
            .stages
            .factory(kind)
            .map(|factory| factory.parameters())
    }

    /// The names of the instances, sorted.
    #[must_use]
    pub fn names(&self) -> Vec<String> {
        lock(&self.shared.entries).keys().cloned().collect()
    }

    /// The names of the instances to start with the application.
    #[must_use]
    pub fn autostart(&self) -> Vec<String> {
        lock(&self.shared.entries)
            .values()
            .filter(|e| e.spec.autostart)
            .map(|e| e.spec.name.clone())
            .collect()
    }

    /// The pipeline definition and the stage parameter descriptors of `spec`, as a start would
    /// find them; the view of the stages with their defaults.
    fn check(&self, spec: &InstanceSpec) -> Result<Vec<InstanceStage>, InstanceError> {
        let invalid = |message: String| {
            InstanceError::new(
                "pipeline.instance_invalid",
                ErrorClass::InvalidInput,
                message,
            )
        };
        let definition = self.definition(spec)?;
        let graph = validate(&definition).map_err(|e| {
            invalid(format!(
                "The pipeline `{}` is not a valid definition: {} issue(s).",
                spec.pipeline,
                e.issues().len()
            ))
        })?;
        for (stage, values) in &spec.parameters {
            let Some((_, node)) = graph.stage(stage) else {
                return Err(invalid(format!("The pipeline has no stage `{stage}`.")));
            };
            let factory = self.shared.stages.factory(node.kind.as_str());
            let descriptors = factory.map_or(&[][..], |f| f.parameters());
            for (key, value) in values {
                let Some(descriptor) = descriptors.iter().find(|d| d.key == *key) else {
                    return Err(invalid(format!(
                        "The stage `{stage}` has no parameter `{key}`."
                    )));
                };
                check_value(descriptor, value).map_err(|issue| {
                    invalid(format!(
                        "The value of `{stage}.{key}` is refused ({}).",
                        issue.code()
                    ))
                })?;
            }
        }
        Ok(graph
            .stages()
            .iter()
            .filter_map(|stage| {
                let factory = self.shared.stages.factory(stage.kind.as_str())?;
                Some(InstanceStage {
                    id: stage.id.to_string(),
                    kind: stage.kind.to_string(),
                    name: None,
                    version: None,
                    parameters: factory
                        .parameters()
                        .iter()
                        .map(|d| ParameterView {
                            descriptor: d.clone(),
                            value: spec
                                .parameters
                                .get(stage.id.as_str())
                                .and_then(|v| v.get(&d.key))
                                .cloned()
                                .unwrap_or_else(|| d.default.clone()),
                        })
                        .collect(),
                })
            })
            .collect())
    }

    fn definition(&self, spec: &InstanceSpec) -> Result<PipelineDescriptor, InstanceError> {
        self.plugin(spec).map(|(_, definition)| definition)
    }

    /// The plugin of `spec` and the pipeline definition it names.
    fn plugin(
        &self,
        spec: &InstanceSpec,
    ) -> Result<(PluginInfo, PipelineDescriptor), InstanceError> {
        let invalid = |message: String| {
            InstanceError::new(
                "pipeline.instance_invalid",
                ErrorClass::InvalidInput,
                message,
            )
        };
        let entry = self
            .shared
            .plugins
            .get(&spec.plugin)
            .ok_or_else(|| invalid(format!("No plugin `{}` is registered.", spec.plugin)))?;
        let Some(info) = entry.info().filter(|_| entry.is_usable()) else {
            return Err(invalid(format!(
                "The plugin `{}` cannot be used.",
                spec.plugin
            )));
        };
        let definition = info
            .available_pipelines
            .iter()
            .find(|p| p.id == spec.pipeline)
            .cloned()
            .ok_or_else(|| {
                invalid(format!(
                    "The plugin `{}` has no pipeline `{}`.",
                    spec.plugin, spec.pipeline
                ))
            })?;
        Ok((info.clone(), definition))
    }

    /// The view of instance `name`.
    ///
    /// # Errors
    ///
    /// `pipeline.unknown_instance`.
    pub fn view(&self, name: &str) -> Result<InstanceView, InstanceError> {
        lock(&self.shared.entries)
            .get(name)
            .map(view_of)
            .ok_or_else(|| InstanceError::unknown(name))
    }

    /// The views of every instance, sorted by name.
    #[must_use]
    pub fn views(&self) -> Vec<InstanceView> {
        lock(&self.shared.entries).values().map(view_of).collect()
    }

    /// Starts instance `name`: builds it, puts it under a supervisor and starts the run. Starting
    /// an instance that runs is a success. A failure is recorded as the instance's last error and
    /// leaves it in `Error`; the application is never affected.
    ///
    /// # Errors
    ///
    /// `pipeline.unknown_instance`; `pipeline.instance_invalid`; `pipeline.source_not_ready` when
    /// the source is not connected yet; `pipeline.source_in_use` naming the instance that holds
    /// the device; `pipeline.hardware_insufficient` (the instance is then `Unsupported`) and the
    /// refusals of the source preparer; the build and start errors.
    pub fn start(&self, name: &str) -> Result<(), InstanceError> {
        let result = self.start_inner(name);
        if let Err(error) = &result {
            self.record_failure(name, error);
        }
        self.publish(name);
        result
    }

    fn record_failure(&self, name: &str, error: &InstanceError) {
        if let Some(entry) = lock(&self.shared.entries).get_mut(name)
            && entry.controller.is_none()
        {
            // A requirement the hardware does not meet is `Unsupported`, not a failure.
            let state = if error.class == ErrorClass::Unsupported {
                State::Unsupported(Reason::new(error.code, reasons::UNSUPPORTED_KEY))
            } else {
                State::Error(Reason::new(error.code, reasons::START_FAILED_KEY))
            };
            entry.idle = (state, SystemTime::now());
            entry.last_error = Some(failure(error.code, &error.message));
        }
    }

    fn start_inner(&self, name: &str) -> Result<(), InstanceError> {
        let (mut spec, mut existing, pending) = {
            let entries = lock(&self.shared.entries);
            let entry = entries
                .get(name)
                .ok_or_else(|| InstanceError::unknown(name))?;
            (
                entry.spec.clone(),
                entry.controller.clone(),
                entry.pending.is_some(),
            )
        };
        // A supervisor that no longer runs (its run ended by a failure) while a saved definition
        // waits: it is removed first, so that the start uses the saved definition (task 232). A
        // running instance is left as it is.
        if pending && existing.as_ref().is_some_and(|c| !c.status().running) {
            self.stop_inner(name)?;
            let entries = lock(&self.shared.entries);
            let entry = entries
                .get(name)
                .ok_or_else(|| InstanceError::unknown(name))?;
            spec.clone_from(&entry.spec);
            existing.clone_from(&entry.controller);
        }
        let controller = match existing {
            Some(controller) => controller,
            None => self.create(&spec)?,
        };
        match controller.execute_blocking(Command::Start, START_TIMEOUT) {
            Ok(CommandOutcome::Started | CommandOutcome::AlreadyRunning) => {
                if let Some(entry) = lock(&self.shared.entries).get_mut(name) {
                    entry.last_error = None;
                }
                Ok(())
            }
            Ok(_) => Ok(()),
            Err(error) => Err(InstanceError::new(
                error.code(),
                error.class(),
                format!("The pipeline did not start: {error}."),
            )),
        }
    }

    fn create(&self, spec: &InstanceSpec) -> Result<Controller, InstanceError> {
        // The same checks as `add`: a definition the plugins do not support is refused with the
        // same reason, before the source is looked at.
        self.check(spec)?;
        let (plugin, definition) = self.plugin(spec)?;
        let graph = validate(&definition).map_err(|e| {
            InstanceError::new(
                "pipeline.instance_invalid",
                ErrorClass::InvalidInput,
                format!(
                    "The pipeline `{}` is not a valid definition: {} issue(s).",
                    spec.pipeline,
                    e.issues().len()
                ),
            )
        })?;
        let Some(source_rate) = self.source_rate(&spec.source) else {
            return Err(InstanceError::new(
                "pipeline.source_not_ready",
                ErrorClass::TemporarilyUnavailable,
                format!(
                    "The source `{}` is not connected and configured.",
                    spec.source
                ),
            ));
        };
        // The hardware requirements of the plugin against the source, before anything is built:
        // an insufficient receiver is refused with the reason, never started to fail later.
        let required = plugin.hardware_requirements.min_sample_rate;
        if source_rate < required {
            return Err(InstanceError::new(
                "pipeline.hardware_insufficient",
                ErrorClass::Unsupported,
                format!(
                    "The source `{}` delivers {source_rate:.0} samples/s; the plugin `{}` needs \
                     at least {required:.0}.",
                    spec.source, spec.plugin
                ),
            ));
        }
        if let Some(prepare) = &self.shared.prepare {
            prepare(spec, &plugin)?;
        }
        let instance = build(
            &BuildRequest {
                graph: &graph,
                values: &spec.parameters,
                profile: &self.shared.profile,
                source_rate,
            },
            &self.shared.stages,
        )
        .map_err(|e| {
            InstanceError::new(
                e.code(),
                e.class(),
                format!("The stage `{}` cannot be built: {e}.", e.stage()),
            )
        })?;
        let inventory: Vec<InstanceStage> = instance
            .inventory()
            .into_iter()
            .map(InstanceStage::from)
            .collect();
        let plan = ExecutionPlan::new(
            &graph,
            &self.shared.profile,
            PlacementPolicy::from_profile(&self.shared.profile),
        );
        let sink = match &self.shared.sinks {
            Some(sinks) if plan.has_sink() => Some(sinks(spec)?),
            _ => None,
        };
        let controller = self
            .shared
            .pipelines
            .create(&spec.source, instance, plan, sink, None)
            .map_err(|error| self.setup_error(spec, &error))?;
        let registered = {
            let mut entries = lock(&self.shared.entries);
            match entries.get_mut(&spec.name) {
                Some(entry) => {
                    // A save during the build replaced the definition (task 232): the built one
                    // is in effect and the saved one waits for the stop.
                    if entry.spec != *spec {
                        entry.pending = Some(Pending::Change(entry.spec.clone()));
                        entry.spec = spec.clone();
                    }
                    entry.controller = Some(controller.clone());
                    entry.inventory = inventory;
                    entry.history = Vec::new();
                    true
                }
                None => false,
            }
        };
        if !registered {
            // A save during the build removed the instance: the pipeline never runs.
            let _ = self
                .shared
                .pipelines
                .remove(&spec.source, DEFAULT_STOP_DEADLINE);
            return Err(InstanceError::unknown(&spec.name));
        }
        Ok(controller)
    }

    fn setup_error(&self, spec: &InstanceSpec, error: &SetupError) -> InstanceError {
        if let SetupError::SourceInUse(device) = error {
            let owner = lock(&self.shared.entries)
                .values()
                .find(|e| e.controller.is_some() && e.spec.source == *device)
                .map(|e| e.spec.name.clone());
            let message = match owner {
                Some(owner) => {
                    format!("The source `{device}` is in use by the instance `{owner}`.")
                }
                None => format!("The source `{device}` is in use by another pipeline."),
            };
            return InstanceError::new("pipeline.source_in_use", ErrorClass::Conflict, message);
        }
        InstanceError::new(
            error.code(),
            error.class(),
            format!("The instance `{}` cannot be set up: {error}.", spec.name),
        )
    }

    /// Stops instance `name` within [`DEFAULT_STOP_DEADLINE`] and frees its source; stopping an
    /// instance that is not running is a success.
    ///
    /// # Errors
    ///
    /// `pipeline.unknown_instance`; the error of a stop that could not complete.
    pub fn stop(&self, name: &str) -> Result<(), InstanceError> {
        let result = self.stop_inner(name);
        self.publish(name);
        result
    }

    fn stop_inner(&self, name: &str) -> Result<(), InstanceError> {
        let (controller, source) = {
            let mut entries = lock(&self.shared.entries);
            let entry = entries
                .get_mut(name)
                .ok_or_else(|| InstanceError::unknown(name))?;
            (entry.controller.take(), entry.spec.source.clone())
        };
        let Some(controller) = controller else {
            return Ok(());
        };
        let history = controller.transitions();
        let outcome = self.shared.pipelines.remove(&source, DEFAULT_STOP_DEADLINE);
        let mut entries = lock(&self.shared.entries);
        if let Some(entry) = entries.get_mut(name) {
            entry.history = history;
            entry.idle = (State::Stopped, SystemTime::now());
            // The saved definition waiting for this stop applies now (task 232).
            match entry.pending.take() {
                Some(Pending::Change(spec)) => {
                    let fresh = self.entry_of(spec);
                    entry.spec = fresh.spec;
                    entry.inventory = fresh.inventory;
                    if fresh.last_error.is_some() {
                        entry.idle = fresh.idle;
                        entry.last_error = fresh.last_error;
                    }
                }
                Some(Pending::Removal) => {
                    entries.remove(name);
                }
                None => {}
            }
        }
        match outcome {
            Some(Err(error)) => Err(InstanceError::new(
                error.code(),
                error.class(),
                format!("The pipeline did not stop cleanly: {error}."),
            )),
            _ => Ok(()),
        }
    }

    /// Stops instance `name` when it runs, then starts it again with its current definition and
    /// parameter values.
    ///
    /// # Errors
    ///
    /// The errors of [`InstanceManager::stop`] and [`InstanceManager::start`].
    pub fn restart(&self, name: &str) -> Result<(), InstanceError> {
        self.stop(name)?;
        self.start(name)
    }

    /// Runs the source preparer again for instance `name` while it runs (task 284): the
    /// composition root calls it when the settings of a source the station does not control
    /// changed. A refusal stops the instance and leaves it in `Error` with the refusal, which is
    /// returned. `None` when the instance does not run, there is no preparer, or it accepts.
    #[must_use]
    pub fn revalidate_source(&self, name: &str) -> Option<InstanceError> {
        let prepare = self.shared.prepare.as_ref()?;
        let spec = {
            let entries = lock(&self.shared.entries);
            let entry = entries.get(name)?;
            entry.controller.as_ref()?;
            entry.spec.clone()
        };
        let (plugin, _) = self.plugin(&spec).ok()?;
        let error = prepare(&spec, &plugin).err()?;
        // The stop's own outcome does not change what is recorded: the refusal.
        let _ = self.stop_inner(name);
        self.record_failure(name, &error);
        self.publish(name);
        Some(error)
    }

    /// Changes parameter values of instance `name`: every value is checked against its descriptor
    /// first and nothing changes when one is refused. A running instance takes only the values of
    /// live parameters (the others need a restart); a stopped one takes them at its next start.
    /// The values are stored through the persistence sink.
    ///
    /// # Errors
    ///
    /// `pipeline.unknown_instance`; `pipeline.unknown_stage`, `pipeline.unknown_parameter` and the
    /// value errors; `pipeline.restart_required`; `pipeline.parameters_not_saved`.
    pub fn set_parameters(
        &self,
        name: &str,
        changes: &[(String, String, ParameterValue)],
    ) -> Result<(), InstanceError> {
        let (spec, controller, inventory) = {
            let entries = lock(&self.shared.entries);
            let entry = entries
                .get(name)
                .ok_or_else(|| InstanceError::unknown(name))?;
            (
                entry.spec.clone(),
                entry.controller.clone(),
                entry.inventory.clone(),
            )
        };
        let running = controller.as_ref().is_some_and(|c| c.status().running);
        for (stage, key, value) in changes {
            let view = inventory.iter().find(|s| s.id == *stage).ok_or_else(|| {
                let error = ChangeError::UnknownStage(stage.clone());
                InstanceError::new(
                    error.code(),
                    ErrorClass::NotFound,
                    format!("The instance has no stage `{stage}`."),
                )
            })?;
            let parameter = view
                .parameters
                .iter()
                .find(|p| p.descriptor.key == *key)
                .ok_or_else(|| {
                    InstanceError::new(
                        "pipeline.unknown_parameter",
                        ErrorClass::InvalidInput,
                        format!("The stage `{stage}` has no parameter `{key}`."),
                    )
                })?;
            check_value(&parameter.descriptor, value).map_err(|issue| {
                InstanceError::new(
                    issue.code(),
                    ErrorClass::InvalidInput,
                    format!("The value of `{stage}.{key}` is refused."),
                )
            })?;
            if running && !parameter.descriptor.live {
                return Err(InstanceError::new(
                    "pipeline.restart_required",
                    ErrorClass::Conflict,
                    format!("`{stage}.{key}` changes only while the instance is stopped."),
                ));
            }
        }
        if running && let Some(controller) = &controller {
            let control = controller.parameters();
            for (stage, key, value) in changes {
                control
                    .request(stage, key, value.clone())
                    .map_err(|error| {
                        InstanceError::new(
                            error.code(),
                            ErrorClass::TemporarilyUnavailable,
                            "The parameter change could not be handed to the stage.",
                        )
                    })?;
            }
        }
        let mut values = spec.parameters;
        for (stage, key, value) in changes {
            values
                .entry(stage.clone())
                .or_default()
                .insert(key.clone(), value.clone());
        }
        if let Some(sink) = &self.shared.persist {
            sink(name, &values).map_err(|message| {
                InstanceError::new(
                    "pipeline.parameters_not_saved",
                    ErrorClass::Internal,
                    format!("The values were applied but not saved: {message}"),
                )
            })?;
        }
        if let Some(entry) = lock(&self.shared.entries).get_mut(name) {
            for (stage, key, value) in changes {
                if let Some(view) = entry.inventory.iter_mut().find(|s| s.id == *stage)
                    && let Some(parameter) = view
                        .parameters
                        .iter_mut()
                        .find(|p| p.descriptor.key == *key)
                {
                    parameter.value = value.clone();
                }
            }
            entry.spec.parameters = values;
            // The stored values may have reached a reconciliation first.
            entry.settle();
        }
        self.publish(name);
        Ok(())
    }
}

fn view_of(entry: &Entry) -> InstanceView {
    let (state, since, stage_states, history) = match &entry.controller {
        Some(controller) => {
            let snapshot = controller.state();
            (
                snapshot.state,
                snapshot.since,
                snapshot.stages,
                controller.transitions(),
            )
        }
        None => (
            entry.idle.0.clone(),
            entry.idle.1,
            Vec::new(),
            entry.history.clone(),
        ),
    };
    InstanceView {
        spec: entry.spec.clone(),
        state,
        since,
        stage_states,
        stages: entry.inventory.clone(),
        last_error: entry.last_error.clone(),
        history,
        restart_needed: entry.pending.is_some(),
    }
}
