// SPDX-License-Identifier: GPL-3.0-or-later

//! Stage management (task 069, `docs/modules/swr-pipeline.md#stage-management`): the registry of
//! stage factories, the builder that turns a validated graph into an instance (all or nothing),
//! the run-time parameter changes delivered at batch boundaries, and the inventory of an
//! instance's stages.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use swr_core::{ErrorClass, OverflowPolicy, PerformanceProfile, Pushed, Receiver, Sender, bounded};
use swr_plugin::{
    BuildContext, BuildError, ContractMismatch, ContractVersion, ParameterDescriptor,
    ParameterIssue, ParameterSet, ParameterValue, PortMismatch, Requirement, Stage, StageFactory,
    StageInfo, Version, check_contract, check_descriptors, check_value, compatible, resolve,
};

use crate::graph::PipelineGraph;
use crate::ident::Identifier;

/// Parameter changes waiting for the next batch boundary, per stage (each stage has its own queue,
/// so the stages of one instance may run on different threads, task 070).
pub const CHANGE_QUEUE: usize = 16;

/// Parameter values given for a build, by stage identifier, then by key.
pub type StageValues = BTreeMap<String, BTreeMap<String, ParameterValue>>;

/// Why a factory was not registered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegistryError {
    /// A factory of this kind is registered already.
    Duplicate(String),
    /// The kind is not an identifier, or its parameter descriptors are not valid.
    Invalid(String),
}

/// The factories the builder can use, by stage kind. Cloning shares nothing: build it once at the
/// composition root.
#[derive(Default)]
pub struct StageRegistry {
    factories: BTreeMap<String, Arc<dyn StageFactory>>,
}

impl fmt::Debug for StageRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.factories.keys()).finish()
    }
}

impl StageRegistry {
    /// An empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A registry with the engine catalog of protocol-independent stages
    /// ([`crate::catalog`]).
    #[must_use]
    pub fn with_catalog() -> Self {
        let mut registry = Self::new();
        for factory in crate::catalog::factories() {
            // The catalog's own descriptors are tested; a failure here is a programming error
            // the catalog tests catch.
            let _ = registry.register(factory);
        }
        registry
    }

    /// Registers a factory.
    ///
    /// # Errors
    ///
    /// `Duplicate`, or `Invalid` for a kind that is not an identifier or invalid descriptors.
    pub fn register(&mut self, factory: Arc<dyn StageFactory>) -> Result<(), RegistryError> {
        let kind = factory.kind().to_owned();
        if Identifier::parse(&kind).is_none() || check_descriptors(factory.parameters()).is_err() {
            return Err(RegistryError::Invalid(kind));
        }
        if self.factories.contains_key(&kind) {
            return Err(RegistryError::Duplicate(kind));
        }
        self.factories.insert(kind, factory);
        Ok(())
    }

    /// The factory of `kind`.
    #[must_use]
    pub fn factory(&self, kind: &str) -> Option<&Arc<dyn StageFactory>> {
        self.factories.get(kind)
    }

    /// Every registered kind, sorted.
    #[must_use]
    pub fn kinds(&self) -> Vec<&str> {
        self.factories.keys().map(String::as_str).collect()
    }
}

/// Why a build failed. Names the stage and the reason; nothing of the instance remains.
#[derive(Clone, Debug, PartialEq)]
pub enum BuildFailure {
    /// No factory is registered for the stage kind (`Not Implemented`; never replaced by a
    /// pass-through).
    NotImplemented {
        /// Stage identifier.
        stage: String,
        /// Its kind.
        kind: String,
    },
    /// The stage needs more than the performance profile of this machine gives (`Unsupported`).
    Unsupported {
        /// Stage identifier.
        stage: String,
        /// The requirement not met.
        requirement: Requirement,
    },
    /// Values were given for a stage the definition does not have.
    UnknownStage(String),
    /// The parameter values of a stage were refused.
    Parameters {
        /// Stage identifier.
        stage: String,
        /// Every issue.
        issues: Vec<ParameterIssue>,
    },
    /// The stage was built against an incompatible contract version.
    Contract {
        /// Stage identifier.
        stage: String,
        /// Why.
        mismatch: ContractMismatch,
    },
    /// The built stage's ports do not match the definition (kind or attributes), or its kind is
    /// not the one asked.
    Ports {
        /// Stage identifier.
        stage: String,
        /// The mismatch, when about a port.
        mismatch: Option<PortMismatch>,
    },
    /// The factory failed.
    Factory {
        /// Stage identifier.
        stage: String,
        /// Its error.
        error: BuildError,
    },
}

impl BuildFailure {
    /// Stable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotImplemented { .. } => "pipeline.stage_not_implemented",
            Self::Unsupported { .. } => "pipeline.stage_unsupported",
            Self::UnknownStage(_) => "pipeline.unknown_stage_values",
            Self::Parameters { .. } => "pipeline.invalid_parameters",
            Self::Contract { .. } => "pipeline.contract_mismatch",
            Self::Ports { .. } => "pipeline.stage_port_mismatch",
            Self::Factory { error, .. } => error.code,
        }
    }

    /// Class: `not_implemented`, `unsupported` or `invalid_input`; a factory error is internal.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::NotImplemented { .. } => ErrorClass::NotImplemented,
            Self::Unsupported { .. } | Self::Contract { .. } => ErrorClass::Unsupported,
            Self::UnknownStage(_) | Self::Parameters { .. } | Self::Ports { .. } => {
                ErrorClass::InvalidInput
            }
            Self::Factory { .. } => ErrorClass::Internal,
        }
    }

    /// The stage concerned.
    #[must_use]
    pub fn stage(&self) -> &str {
        match self {
            Self::NotImplemented { stage, .. }
            | Self::Unsupported { stage, .. }
            | Self::Parameters { stage, .. }
            | Self::Contract { stage, .. }
            | Self::Ports { stage, .. }
            | Self::Factory { stage, .. }
            | Self::UnknownStage(stage) => stage,
        }
    }
}

impl fmt::Display for BuildFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotImplemented { stage, kind } => {
                write!(
                    f,
                    "stage `{stage}`: no stage `{kind}` exists in this version"
                )
            }
            Self::Unsupported { stage, requirement } => write!(
                f,
                "stage `{stage}` needs {} of at least {} on this machine",
                requirement.parameter.key(),
                requirement.minimum
            ),
            Self::UnknownStage(stage) => write!(f, "no stage `{stage}` in the definition"),
            Self::Parameters { stage, issues } => {
                write!(f, "stage `{stage}`: ")?;
                for (n, issue) in issues.iter().enumerate() {
                    if n > 0 {
                        f.write_str("; ")?;
                    }
                    write!(f, "{issue}")?;
                }
                Ok(())
            }
            Self::Contract { stage, mismatch } => write!(f, "stage `{stage}`: {mismatch}"),
            Self::Ports { stage, .. } => {
                write!(
                    f,
                    "stage `{stage}` does not have the ports of the definition"
                )
            }
            Self::Factory { stage, error } => write!(f, "stage `{stage}`: {}", error.message),
        }
    }
}

impl std::error::Error for BuildFailure {}

/// What the builder needs.
#[derive(Clone, Copy, Debug)]
pub struct BuildRequest<'a> {
    /// The validated graph.
    pub graph: &'a PipelineGraph,
    /// Parameter values resolved by the caller (the builder never reads the configuration).
    pub values: &'a StageValues,
    /// The performance profile of this machine.
    pub profile: &'a PerformanceProfile,
    /// Sample rate of the source.
    pub source_rate: f64,
}

/// A stage of an instance.
pub struct BuiltStage {
    id: Identifier,
    descriptors: Vec<ParameterDescriptor>,
    values: ParameterSet,
    stage: Box<dyn Stage>,
    changes: Receiver<Change>,
}

impl BuiltStage {
    /// Identifier in the pipeline.
    #[must_use]
    pub fn id(&self) -> &Identifier {
        &self.id
    }

    /// The stage, read only (the status and counters sampled by the engine, task 071).
    #[must_use]
    pub fn stage(&self) -> &dyn Stage {
        self.stage.as_ref()
    }

    /// The stage (the executor of task 070 drives it).
    pub fn stage_mut(&mut self) -> &mut dyn Stage {
        self.stage.as_mut()
    }

    /// The stage's description.
    #[must_use]
    pub fn info(&self) -> &StageInfo {
        self.stage.info()
    }

    /// Applies the changes queued for this stage since the last call, adding them to `result`.
    /// Called by the thread that runs the stage, at a batch boundary; takes no lock and allocates
    /// nothing unless a change is refused.
    pub fn apply_pending(&mut self, result: &mut Applied) {
        while let Ok(received) = self.changes.try_pop() {
            let change = received.item;
            match self.stage.apply(&change.key, &change.value) {
                Ok(()) => {
                    self.values.set_value(&change.key, change.value);
                    result.applied += 1;
                }
                Err(_) => result.refused.push((self.id.to_string(), change.key)),
            }
        }
    }
}

/// A requested parameter change, queued for one stage.
#[derive(Debug)]
struct Change {
    key: String,
    value: ParameterValue,
}

/// The control side of one stage: its descriptors and the producer end of its change queue.
struct StageControl {
    id: String,
    descriptors: Vec<ParameterDescriptor>,
    sender: Mutex<Sender<Change>>,
}

/// Why a parameter change was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChangeError {
    /// No such stage in the instance.
    UnknownStage(String),
    /// The value was refused.
    Parameter(ParameterIssue),
    /// The parameter cannot change while the pipeline runs: stop it, change, start again.
    RestartRequired(String),
    /// Too many changes wait for the next batch boundary; try again.
    Busy,
}

impl ChangeError {
    /// Stable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownStage(_) => "pipeline.unknown_stage",
            Self::Parameter(issue) => issue.code(),
            Self::RestartRequired(_) => "pipeline.restart_required",
            Self::Busy => "pipeline.changes_busy",
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Validates parameter changes and hands them to the instance; cheap to clone, usable from any
/// thread (the API). The instance applies them at its next batch boundary.
#[derive(Clone)]
pub struct ParameterControl {
    stages: Arc<Vec<StageControl>>,
    running: Arc<AtomicBool>,
}

impl fmt::Debug for ParameterControl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ParameterControl")
            .field("running", &self.running.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl ParameterControl {
    /// Requests a change of `key` of stage `stage`.
    ///
    /// # Errors
    ///
    /// [`ChangeError`]: unknown stage, invalid value, restart required while running, or busy.
    pub fn request(
        &self,
        stage: &str,
        key: &str,
        value: ParameterValue,
    ) -> Result<(), ChangeError> {
        let control = self
            .stages
            .iter()
            .find(|control| control.id == stage)
            .ok_or_else(|| ChangeError::UnknownStage(stage.to_owned()))?;
        let descriptor = control
            .descriptors
            .iter()
            .find(|d| d.key == key)
            .ok_or_else(|| ChangeError::Parameter(ParameterIssue::Unknown(key.to_owned())))?;
        check_value(descriptor, &value).map_err(ChangeError::Parameter)?;
        if self.running.load(Ordering::Acquire) && !descriptor.live {
            return Err(ChangeError::RestartRequired(key.to_owned()));
        }
        match lock(&control.sender).push(Change {
            key: key.to_owned(),
            value,
        }) {
            Pushed::Accepted => Ok(()),
            _ => Err(ChangeError::Busy),
        }
    }
}

/// One parameter of a stage in the inventory.
#[derive(Clone, Debug, PartialEq)]
pub struct ParameterView {
    /// Its descriptor.
    pub descriptor: ParameterDescriptor,
    /// Its current value.
    pub value: ParameterValue,
}

/// One stage of an instance, for the API (task 074).
#[derive(Clone, Debug, PartialEq)]
pub struct StageView {
    /// Identifier in the pipeline.
    pub id: String,
    /// Stage kind.
    pub kind: String,
    /// Name.
    pub name: String,
    /// Version of the stage.
    pub version: Version,
    /// Contract version it was built against.
    pub contract: ContractVersion,
    /// Parameters with their current values.
    pub parameters: Vec<ParameterView>,
}

/// A built pipeline instance: its stages in execution order, ready for the executor (task 070).
pub struct Instance {
    id: Identifier,
    stages: Vec<BuiltStage>,
    control: ParameterControl,
}

impl fmt::Debug for Instance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Instance")
            .field("id", &self.id)
            .field(
                "stages",
                &self
                    .stages
                    .iter()
                    .map(|s| s.id.as_str())
                    .collect::<Vec<_>>(),
            )
            .finish_non_exhaustive()
    }
}

/// The result of applying the pending changes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Applied {
    /// Changes applied.
    pub applied: usize,
    /// Changes the stage refused, with the stage and key.
    pub refused: Vec<(String, String)>,
}

impl Instance {
    /// Identifier of the pipeline.
    #[must_use]
    pub fn id(&self) -> &Identifier {
        &self.id
    }

    /// The stages, in execution order.
    pub fn stages_mut(&mut self) -> &mut [BuiltStage] {
        &mut self.stages
    }

    /// Number of stages.
    #[must_use]
    pub fn len(&self) -> usize {
        self.stages.len()
    }

    /// Whether it has no stage (never true for a built instance).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.stages.is_empty()
    }

    /// The control that validates and queues parameter changes (any thread).
    #[must_use]
    pub fn control(&self) -> ParameterControl {
        self.control.clone()
    }

    /// Whether the instance runs: while it does, a change of a parameter that is not live is
    /// refused. Set by the executor (task 070).
    pub fn set_running(&self, running: bool) {
        self.control.running.store(running, Ordering::Release);
    }

    /// Applies the changes queued since the last call, stage by stage. While the instance runs,
    /// each execution unit applies those of its own stages at its batch boundaries
    /// ([`BuiltStage::apply_pending`]); it takes no lock (the queues are lock-free on this side).
    pub fn apply_pending(&mut self) -> Applied {
        let mut result = Applied::default();
        for built in &mut self.stages {
            built.apply_pending(&mut result);
        }
        result
    }

    /// Identifiers of the stages, in execution order.
    pub(crate) fn stage_ids(&self) -> Vec<String> {
        self.stages.iter().map(|s| s.id.to_string()).collect()
    }

    /// Takes the stages out to run them (execution control, task 070); the instance keeps its
    /// identifier and control and gets them back with [`Instance::restore_stages`].
    pub(crate) fn take_stages(&mut self) -> Vec<BuiltStage> {
        std::mem::take(&mut self.stages)
    }

    /// Gives the stages back, in execution order.
    pub(crate) fn restore_stages(&mut self, stages: Vec<BuiltStage>) {
        self.stages = stages;
    }

    /// The stages with their descriptors and current parameter values.
    #[must_use]
    pub fn inventory(&self) -> Vec<StageView> {
        self.stages
            .iter()
            .map(|built| {
                let info = built.stage.info();
                StageView {
                    id: built.id.to_string(),
                    kind: info.kind.clone(),
                    name: info.name.clone(),
                    version: info.version,
                    contract: info.contract,
                    parameters: built
                        .descriptors
                        .iter()
                        .map(|d| ParameterView {
                            descriptor: d.clone(),
                            value: built
                                .values
                                .get(&d.key)
                                .cloned()
                                .unwrap_or_else(|| d.default.clone()),
                        })
                        .collect(),
                }
            })
            .collect()
    }
}

/// Builds an instance: every check first (factories, requirements, parameters), then each stage in
/// order (contract version, kind and ports checked as it is built). On any failure the stages
/// already built are dropped before returning: no partial instance is observable.
///
/// # Errors
///
/// [`BuildFailure`] naming the stage.
#[allow(clippy::too_many_lines)] // the checks, then the build, in one readable sequence
pub fn build(
    request: &BuildRequest<'_>,
    registry: &StageRegistry,
) -> Result<Instance, BuildFailure> {
    let graph = request.graph;
    if let Some(unknown) = request.values.keys().find(|id| graph.stage(id).is_none()) {
        return Err(BuildFailure::UnknownStage(unknown.clone()));
    }
    let empty = BTreeMap::new();
    let mut plan = Vec::with_capacity(graph.stages().len());
    for stage in graph.stages() {
        let id = stage.id.to_string();
        let factory =
            registry
                .factory(stage.kind.as_str())
                .ok_or_else(|| BuildFailure::NotImplemented {
                    stage: id.clone(),
                    kind: stage.kind.to_string(),
                })?;
        if let Some(requirement) = factory
            .requirements()
            .iter()
            .find(|r| request.profile.value(r.parameter) < r.minimum)
        {
            return Err(BuildFailure::Unsupported {
                stage: id,
                requirement: *requirement,
            });
        }
        let given = request.values.get(&id).unwrap_or(&empty);
        let values =
            resolve(factory.parameters(), given).map_err(|issues| BuildFailure::Parameters {
                stage: id.clone(),
                issues,
            })?;
        plan.push((stage, Arc::clone(factory), values));
    }
    let mut built: Vec<BuiltStage> = Vec::with_capacity(plan.len());
    let mut controls: Vec<StageControl> = Vec::with_capacity(plan.len());
    let mut rate = request.source_rate;
    for (stage, factory, values) in plan {
        let id = stage.id.to_string();
        let context = BuildContext {
            profile: request.profile,
            input_rate: rate,
        };
        let instance = factory
            .build(&values, &context)
            .map_err(|error| BuildFailure::Factory {
                stage: id.clone(),
                error,
            })?;
        let info = instance.info();
        check_contract(info.contract).map_err(|mismatch| BuildFailure::Contract {
            stage: id.clone(),
            mismatch,
        })?;
        if info.kind != stage.kind.as_str() {
            return Err(BuildFailure::Ports {
                stage: id,
                mismatch: None,
            });
        }
        let ports = |declared: Option<&crate::graph::Port>,
                     actual: Option<swr_plugin::PortSpec>| {
            match (declared, actual) {
                (None, None) => Ok(()),
                (Some(d), Some(a)) => compatible((d.kind, d.attributes), (a.kind, a.attributes)),
                _ => Err(PortMismatch::UnitSize),
            }
        };
        // An output the definition does not link (the chain ends at this stage) is not used:
        // the executor drops what the stage writes there. Every declared port must match.
        let output = stage
            .outputs
            .first()
            .map_or(Ok(()), |declared| ports(Some(declared), info.output));
        ports(stage.inputs.first(), info.input)
            .and(output)
            .map_err(|mismatch| BuildFailure::Ports {
                stage: id.clone(),
                mismatch: Some(mismatch),
            })?;
        rate = factory.output_rate(&values, rate);
        let (sender, changes) = bounded(CHANGE_QUEUE, OverflowPolicy::Reject)
            .unwrap_or_else(|_| unreachable!("capacity above 0"));
        controls.push(StageControl {
            id: id.clone(),
            descriptors: factory.parameters().to_vec(),
            sender: Mutex::new(sender),
        });
        built.push(BuiltStage {
            id: stage.id.clone(),
            descriptors: factory.parameters().to_vec(),
            values,
            stage: instance,
            changes,
        });
    }
    let control = ParameterControl {
        stages: Arc::new(controls),
        running: Arc::new(AtomicBool::new(false)),
    };
    Ok(Instance {
        id: graph.id().clone(),
        stages: built,
        control,
    })
}
