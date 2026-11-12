// SPDX-License-Identifier: GPL-3.0-or-later

//! Placement of the stages on threads (task 070, `docs/modules/swr-pipeline.md#execution-control`):
//! consecutive stages are grouped into execution units, one worker thread per unit, according to a
//! policy derived from the performance profile. Stage code is the same in every placement.

use std::ops::Range;

use swr_core::{Parameter, PerformanceProfile};
use swr_plugin::DataKind;

use crate::graph::PipelineGraph;

/// How the stages of a pipeline are grouped into execution units.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Placement {
    /// Every stage on one thread (`mergePipelineSegments`: limited hardware).
    Merged,
    /// A signal unit and a decode unit: the decode unit starts at the first stage whose input is
    /// decoded data (soft symbols, bits, frames, packets or products). A chain without such a
    /// stage has one unit.
    SignalDecode,
    /// One unit per stage, up to the unit limit (diagnostics and tests of the engine).
    PerStage,
}

impl Placement {
    /// Stable `snake_case` identifier.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Merged => "merged",
            Self::SignalDecode => "signal_decode",
            Self::PerStage => "per_stage",
        }
    }
}

/// A placement and the most threads one pipeline may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlacementPolicy {
    /// The grouping.
    pub placement: Placement,
    /// Most execution units (worker threads) of one pipeline, at least 1: the profile's
    /// `dspWorkerCount`. Beyond it, the last unit takes the remaining stages.
    pub max_units: usize,
}

impl PlacementPolicy {
    /// The policy of this machine: `Merged` when the profile merges the pipeline segments
    /// (Raspberry Pi 3), `SignalDecode` otherwise; at most `dspWorkerCount` units.
    #[must_use]
    pub fn from_profile(profile: &PerformanceProfile) -> Self {
        let placement = if profile.flag(Parameter::MergePipelineSegments) {
            Placement::Merged
        } else {
            Placement::SignalDecode
        };
        Self {
            placement,
            max_units: profile.count(Parameter::DspWorkerCount).max(1),
        }
    }

    /// The stage ranges of the units for `graph`, in execution order.
    #[must_use]
    pub fn units(&self, graph: &PipelineGraph) -> Vec<Range<usize>> {
        let count = graph.stages().len();
        let mut starts: Vec<usize> = match self.placement {
            Placement::Merged => Vec::new(),
            Placement::SignalDecode => graph
                .stages()
                .iter()
                .position(|stage| stage.inputs.first().is_some_and(|p| decoded(p.kind)))
                .filter(|&first| first > 0)
                .into_iter()
                .collect(),
            Placement::PerStage => (1..count).collect(),
        };
        starts.truncate(self.max_units.max(1) - 1);
        let mut ranges = Vec::with_capacity(starts.len() + 1);
        let mut begin = 0;
        for start in starts {
            ranges.push(begin..start);
            begin = start;
        }
        ranges.push(begin..count);
        ranges
    }
}

/// Whether a data kind is decoded data (the decode segment of `docs/architecture/threading.md`).
fn decoded(kind: DataKind) -> bool {
    !matches!(kind, DataKind::Iq | DataKind::Complex | DataKind::Real)
}

/// One execution unit of a plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitPlan {
    /// Name of its thread: `swr-sig-<pipeline>`, `swr-dec-<pipeline>`, or `swr-u<n>-<pipeline>`
    /// for the units of `PerStage`.
    pub thread: String,
    /// Its stages, as indexes in execution order.
    pub stages: Range<usize>,
    /// Capacity of the link to the next unit (from the graph and the profile); `None` for the
    /// last unit.
    pub link_capacity: Option<usize>,
}

/// Where each stage of a pipeline runs: the units, their threads and the links between them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExecutionPlan {
    pipeline: String,
    policy: PlacementPolicy,
    units: Vec<UnitPlan>,
    stage_ids: Vec<String>,
    sink_capacity: Option<usize>,
}

impl ExecutionPlan {
    /// The plan of `graph` on this machine.
    #[must_use]
    pub fn new(
        graph: &PipelineGraph,
        profile: &PerformanceProfile,
        policy: PlacementPolicy,
    ) -> Self {
        let capacities = graph.capacities(profile);
        let ranges = policy.units(graph);
        let id = graph.id().as_str();
        let count = ranges.len();
        let units = ranges
            .into_iter()
            .enumerate()
            .map(|(n, stages)| {
                let thread = match (policy.placement, n) {
                    (Placement::PerStage, _) => format!("swr-u{n}-{id}"),
                    (_, 0) => format!("swr-sig-{id}"),
                    _ => format!("swr-dec-{id}"),
                };
                // Link `i` of a chain feeds stage `i` (link 0 comes from the source).
                let link_capacity = (n + 1 < count)
                    .then(|| capacities.get(stages.end).copied().unwrap_or(1).max(1));
                UnitPlan {
                    thread,
                    stages,
                    link_capacity,
                }
            })
            .collect();
        let sink_capacity = graph
            .sink_link()
            .and_then(|_| capacities.last().copied())
            .map(|c| c.max(1));
        Self {
            pipeline: id.to_owned(),
            policy,
            units,
            stage_ids: graph.stages().iter().map(|s| s.id.to_string()).collect(),
            sink_capacity,
        }
    }

    /// Identifier of the pipeline.
    #[must_use]
    pub fn pipeline(&self) -> &str {
        &self.pipeline
    }

    /// The policy the plan follows.
    #[must_use]
    pub fn policy(&self) -> PlacementPolicy {
        self.policy
    }

    /// The units in execution order.
    #[must_use]
    pub fn units(&self) -> &[UnitPlan] {
        &self.units
    }

    /// Identifiers of the stages, in execution order.
    #[must_use]
    pub fn stage_ids(&self) -> &[String] {
        &self.stage_ids
    }

    /// Whether the chain ends at the product sink.
    #[must_use]
    pub fn has_sink(&self) -> bool {
        self.sink_capacity.is_some()
    }

    /// Capacity of the link to the sink: the size of the bounded queue the sink implementation
    /// keeps (the composition root sizes its product queue with it).
    #[must_use]
    pub fn sink_capacity(&self) -> Option<usize> {
        self.sink_capacity
    }
}
