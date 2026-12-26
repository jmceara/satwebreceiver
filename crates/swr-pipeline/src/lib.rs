// SPDX-License-Identifier: GPL-3.0-or-later

//! Pipeline Engine (layer 3).
//!
//! The pipeline graph model and the definition validator (task 067,
//! `docs/architecture/pipelines.md`), stage management: the factory registry, the builder, the
//! run-time parameter changes and the engine catalog (task 069), execution control: units on
//! worker threads, links with backpressure, the supervisor and its commands (task 070), states
//! (task 071), error management: failure classes, isolation, bounded recovery (task 072) and
//! metrics: per stage, link and pipeline, published as snapshots (task 073). Holds no protocol name, constant or satellite
//! fact. Documentation: `docs/modules/swr-pipeline.md`.

mod build;
pub mod catalog;
mod chain;
mod error;
mod graph;
mod ident;
mod instances;
mod run;
mod state;
mod validate;

pub use build::{
    Applied, BuildFailure, BuildRequest, BuiltStage, CHANGE_QUEUE, ChangeError, Instance,
    ParameterControl, ParameterView, RegistryError, StageRegistry, StageValues, StageView, build,
};
pub use chain::{
    Chain, ChainLayout, ChainProduced, ChainReason, ChainStage, ChainStageId, ChainState, Role,
    RoleSpec, derive as derive_chain,
};
pub use error::{DefinitionError, ERROR_CODES, IdentifierField, Issue, NonLinear};
pub use graph::{Link, Node, PipelineGraph, Port, Stage};
pub use ident::{Identifier, MAX_IDENTIFIER_LEN};
pub use instances::{
    InstanceChange, InstanceDiff, InstanceError, InstanceFailure, InstanceManager, InstanceSpec,
    InstanceStage, InstanceView, MAX_INSTANCES, RateProbe, Reconciliation, START_TIMEOUT,
    SinkFactory, SourceConnector, SourcePreparer, ValuesSink, diff_instances,
};
pub use run::{
    COMMAND_QUEUE, Clock, Command, CommandError, CommandOutcome, Controller, DEFAULT_STOP_DEADLINE,
    ErrorNotice, ErrorRecord, ErrorReport, ExecutionPlan, FailureClass, Fault, Hysteresis,
    LatencyMetrics, LinkMetrics, ManualClock, MetricsPolicy, Pipeline, PipelineIo, PipelineMetrics,
    Pipelines, Placement, PlacementPolicy, ProductSink, RecoveryPolicy, RecoveryView, Refused,
    RunEvent, RunMetrics, RunObserver, RunStatus, SetupError, SourceFactory, SourceOpener,
    StageErrors, StageMetrics, StatePolicy, StopReport, SupervisorOptions, SystemClock, Ticket,
    Unbuildable, UnitPlan, UnitView, item_unit,
};
pub use state::{
    IllegalTransition, Reason, StageState, State, StateKind, StateSnapshot, TRANSITION_HISTORY,
    Transition, aggregate, reasons,
};
pub use validate::{MAX_LINKS, MAX_NAME_CHARS, MAX_STAGES, validate};

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(
        "swr-pipeline",
        "Pipeline Engine",
        3,
        StandardState::Available,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_reports_available_in_layer_three() {
        let d = descriptor();
        assert_eq!(d.id(), "swr-pipeline");
        assert_eq!(d.layer(), 3);
        assert_eq!(d.state(), &StandardState::Available);
    }

    #[test]
    fn every_code_is_namespaced() {
        for code in ERROR_CODES {
            assert!(swr_core::is_valid_code("pipeline", code), "{code}");
        }
    }
}
