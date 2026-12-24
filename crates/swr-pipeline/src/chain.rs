// SPDX-License-Identifier: GPL-3.0-or-later

//! The signal chain of a reception (task 413): per stage of the chain, what entered, what was
//! used, what was lost and what was dropped on purpose, in the unit the stage receives.
//!
//! The chain is **derived** from the counters the engine and the stages already keep (the
//! per-stage meters of [`PipelineMetrics`] and the well-known counters of the stage contract), so
//! the data path gains no code and no cost: the stages count once per batch with relaxed atomics
//! and a sampler reads them. A [`ChainLayout`] says which stages of a pipeline play which role;
//! the composition root owns the layouts because `swr-pipeline` knows no protocol.
//! `docs/modules/swr-pipeline.md#signal-chain`.
//!
//! Honesty rules: a number that no counter provides is `None`, never zero; a role whose stage
//! has no counter is [`ChainState::NotImplemented`]; an `out` that is not counted by the stage
//! but is `in − lost − dropped` is marked `out_derived`.

use swr_plugin::WellKnown;

use crate::run::{PipelineMetrics, StageMetrics};

/// A stage of the chain, in the order of the signal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChainStageId {
    /// IQ samples taken from the source by the pipeline.
    Receiver,
    /// Samples in, symbols out.
    Demodulator,
    /// Frames delivered by the frame synchronizer.
    FrameSync,
    /// Frames through error correction.
    ErrorCorrection,
    /// Packets rebuilt from the frames.
    Packets,
    /// Files rebuilt from the packets.
    Files,
    /// Images received.
    Images,
    /// Products stored.
    Storage,
}

impl ChainStageId {
    /// Every stage, in the order of the signal.
    pub const ALL: [Self; 8] = [
        Self::Receiver,
        Self::Demodulator,
        Self::FrameSync,
        Self::ErrorCorrection,
        Self::Packets,
        Self::Files,
        Self::Images,
        Self::Storage,
    ];

    /// The identifier of the API and of the measurements (hyphens become `_` in a name).
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Receiver => "receiver",
            Self::Demodulator => "demodulator",
            Self::FrameSync => "frame-sync",
            Self::ErrorCorrection => "error-correction",
            Self::Packets => "packets",
            Self::Files => "files",
            Self::Images => "images",
            Self::Storage => "storage",
        }
    }

    /// What the stage counts: the unit it receives.
    #[must_use]
    pub fn unit(self) -> &'static str {
        match self {
            Self::Receiver | Self::Demodulator => "samples",
            Self::FrameSync | Self::ErrorCorrection => "frames",
            Self::Packets => "packets",
            Self::Files => "files",
            Self::Images => "images",
            Self::Storage => "products",
        }
    }
}

/// Whether a stage of the chain has counters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChainState {
    /// The stage counts; the numbers are present once a run produced them.
    Counting,
    /// The stage exists in the protocol but no counter feeds it yet: every number is `None`.
    NotImplemented,
}

impl ChainState {
    /// The identifier of the API.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Counting => "counting",
            Self::NotImplemented => "notImplemented",
        }
    }
}

/// A count with the fixed reason it is counted under. `reason` identifies a translation of the
/// interface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChainReason {
    /// Fixed identifier.
    pub reason: &'static str,
    /// How many.
    pub count: u64,
}

/// What a stage produces, when that differs from what it passes on (the next stage starts again
/// in its own unit).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChainProduced {
    /// How many.
    pub count: u64,
    /// Of what: `symbols`.
    pub unit: &'static str,
}

/// One stage of the chain.
#[derive(Clone, Debug, PartialEq)]
pub struct ChainStage {
    /// Which stage.
    pub stage: ChainStageId,
    /// Whether it counts.
    pub state: ChainState,
    /// What it receives, per [`ChainStageId::unit`].
    pub unit: &'static str,
    /// Entered.
    pub input: Option<u64>,
    /// The part of `input` that was used.
    pub output: Option<u64>,
    /// `output` is `input − lost − dropped − pending`, not a count of the stage.
    pub out_derived: bool,
    /// Damage, by reason; `None` when the stage does not count its losses.
    pub lost: Option<Vec<ChainReason>>,
    /// Left out by a decision of the settings, by reason; `None` when the stage has no such
    /// decision that is counted.
    pub dropped: Option<Vec<ChainReason>>,
    /// Still held by the stage.
    pub pending: Option<u64>,
    /// What it produces in its own unit, if it changes unit.
    pub produced: Option<ChainProduced>,
    /// Events that are not part of the balance (lock losses, gaps): reason and count.
    pub events: Vec<ChainReason>,
}

impl ChainStage {
    fn not_implemented(stage: ChainStageId) -> Self {
        Self {
            stage,
            state: ChainState::NotImplemented,
            unit: stage.unit(),
            input: None,
            output: None,
            out_derived: false,
            lost: None,
            dropped: None,
            pending: None,
            produced: None,
            events: Vec::new(),
        }
    }

    fn counting(stage: ChainStageId) -> Self {
        Self {
            state: ChainState::Counting,
            ..Self::not_implemented(stage)
        }
    }

    /// Sum of the `lost` counts.
    #[must_use]
    pub fn lost_total(&self) -> Option<u64> {
        self.lost
            .as_ref()
            .map(|l| l.iter().map(|r| r.count).fold(0, u64::saturating_add))
    }

    /// Sum of the `dropped` counts.
    #[must_use]
    pub fn dropped_total(&self) -> Option<u64> {
        self.dropped
            .as_ref()
            .map(|l| l.iter().map(|r| r.count).fold(0, u64::saturating_add))
    }

    /// Whether `in = out + lost + dropped + pending` holds; `None` when a term is not counted
    /// (a stage that does not count its losses cannot be checked, and is not zero).
    #[must_use]
    pub fn balanced(&self) -> Option<bool> {
        let (input, output) = (self.input?, self.output?);
        let lost = self.lost_total()?;
        let dropped = self.dropped_total().unwrap_or(0);
        let pending = self.pending?;
        Some(
            output
                .saturating_add(lost)
                .saturating_add(dropped)
                .saturating_add(pending)
                == input,
        )
    }
}

/// The chain of one pipeline instance.
#[derive(Clone, Debug, PartialEq)]
pub struct Chain {
    /// The pipeline definition (`PipelineMetrics::pipeline`).
    pub pipeline: String,
    /// The run the counters belong to; `None` when the pipeline never ran.
    pub run: Option<u64>,
    /// The run is in progress.
    pub running: bool,
    /// The stages the protocol has, in order of the signal.
    pub stages: Vec<ChainStage>,
}

/// What a role of the chain reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Samples taken by the first stage of the pipeline.
    Receiver,
    /// Samples into the first of `stages` (`stages[0]`), symbols out of the last.
    Demodulator,
    /// `FramesSynchronized` of the stage; its lock losses, slips and markers with errors.
    FrameSync,
    /// Frames from `FramesSynchronized` of `frames_from`, lost as `DecodingErrors` of the stage.
    ErrorCorrection,
    /// `PacketsReceived` and `PacketsLost` of the stage.
    Packets,
    /// `FilesReconstructed` of the stage.
    Files,
    /// `ImagesReceived` of the stage.
    Images,
    /// A stage of the protocol that no counter feeds yet.
    Storage,
}

/// A role and the stages of the engine it reads.
#[derive(Clone, Copy, Debug)]
pub struct RoleSpec {
    /// The role.
    pub role: Role,
    /// Stage ids of the pipeline: one, or first and last for [`Role::Demodulator`]; none for
    /// [`Role::Storage`].
    pub stages: &'static [&'static str],
    /// The stage whose `FramesSynchronized` is the input of [`Role::ErrorCorrection`]; the stage
    /// itself when `None`.
    pub frames_from: Option<&'static str>,
}

/// The stages of a pipeline definition that play the roles of the chain.
#[derive(Clone, Copy, Debug)]
pub struct ChainLayout {
    /// Identifier of the pipeline definition.
    pub pipeline: &'static str,
    /// The roles, in order of the signal.
    pub roles: &'static [RoleSpec],
}

fn find<'a>(stages: &'a [StageMetrics], id: &str) -> Option<&'a StageMetrics> {
    stages.iter().find(|s| s.stage == id)
}

fn reason(reason: &'static str, count: Option<u64>) -> Option<ChainReason> {
    count.map(|count| ChainReason { reason, count })
}

/// The chain of `metrics` read through `layout`. A pipeline that never ran, or whose collection
/// was off, has every number `None` (absent, not zero).
#[must_use]
pub fn derive(metrics: &PipelineMetrics, layout: &ChainLayout) -> Chain {
    let run = metrics.run.as_ref();
    let stages: &[StageMetrics] = run.map_or(&[], |r| r.stages.as_slice());
    let mut out = Vec::with_capacity(layout.roles.len());
    for spec in layout.roles {
        out.push(role_stage(spec, run.and_then(|r| r.input_samples), stages));
    }
    Chain {
        pipeline: metrics.pipeline.clone(),
        run: run.map(|r| r.number),
        running: run.is_some_and(|r| r.running),
        stages: out,
    }
}

#[allow(clippy::too_many_lines)]
fn role_stage(spec: &RoleSpec, input_samples: Option<u64>, stages: &[StageMetrics]) -> ChainStage {
    let first = spec.stages.first().and_then(|id| find(stages, id));
    let known = |key| first.and_then(|s| s.known.get(key));
    match spec.role {
        Role::Storage => ChainStage::not_implemented(ChainStageId::Storage),
        Role::Receiver => {
            let mut s = ChainStage::counting(ChainStageId::Receiver);
            // Everything the pipeline took from the source was handed on; what the source or
            // the processing queue dropped before is not a count of this stage (`lost: None`),
            // the queue gaps are an event.
            s.input = input_samples;
            s.output = s.input;
            s.pending = s.input.map(|_| 0);
            s.events.extend(reason(
                "queue_gaps",
                stages.first().map(|f| f.discontinuities),
            ));
            if s.input.is_none() {
                s.events.clear();
            }
            s
        }
        Role::Demodulator => {
            let mut s = ChainStage::counting(ChainStageId::Demodulator);
            let last = spec.stages.last().and_then(|id| find(stages, id));
            s.input = first.map(|f| f.items_in);
            s.output = s.input;
            s.pending = s.input.map(|_| 0);
            s.produced = last.and_then(|l| {
                l.items_out_unit.map(|unit| ChainProduced {
                    count: l.items_out,
                    unit,
                })
            });
            s
        }
        Role::FrameSync => {
            let mut s = ChainStage::counting(ChainStageId::FrameSync);
            s.input = known(WellKnown::FramesSynchronized);
            s.output = s.input;
            s.pending = s.input.map(|_| 0);
            s.events
                .extend(reason("sync_losses", known(WellKnown::SyncLosses)));
            s.events
                .extend(reason("sync_slips", known(WellKnown::SyncSlips)));
            s.events.extend(reason(
                "markers_with_errors",
                known(WellKnown::MarkersWithErrors),
            ));
            s
        }
        Role::ErrorCorrection => {
            let mut s = ChainStage::counting(ChainStageId::ErrorCorrection);
            let from = spec.frames_from.and_then(|id| find(stages, id)).or(first);
            s.input = from.and_then(|f| f.known.get(WellKnown::FramesSynchronized));
            let uncorrectable = known(WellKnown::DecodingErrors);
            s.lost = uncorrectable.map(|c| {
                vec![ChainReason {
                    reason: "uncorrectable",
                    count: c,
                }]
            });
            // The stage counts what it could not correct, not what it passed on: frames still
            // in a link queue between the two stages count as passed (at most the link
            // capacity).
            s.out_derived = true;
            s.output = match (s.input, uncorrectable) {
                (Some(i), Some(l)) => Some(i.saturating_sub(l)),
                _ => None,
            };
            s.pending = s.output.map(|_| 0);
            s
        }
        Role::Packets => {
            let mut s = ChainStage::counting(ChainStageId::Packets);
            let (received, lost) = (
                known(WellKnown::PacketsReceived),
                known(WellKnown::PacketsLost),
            );
            // `PacketsLost` are the packets missing in the sequence: the packets expected are
            // those received plus those missing.
            if let (Some(r), Some(l)) = (received, lost) {
                s.input = Some(r.saturating_add(l));
                s.output = Some(r);
                s.lost = Some(vec![ChainReason {
                    reason: "sequence_gap",
                    count: l,
                }]);
                s.pending = Some(0);
            }
            s
        }
        Role::Files => {
            let mut s = ChainStage::counting(ChainStageId::Files);
            // Files that began and never completed are not counted by the stage.
            s.output = known(WellKnown::FilesReconstructed);
            s.input = s.output;
            s.pending = s.output.map(|_| 0);
            s
        }
        Role::Images => {
            let mut s = ChainStage::counting(ChainStageId::Images);
            s.output = known(WellKnown::ImagesReceived);
            s.input = s.output;
            s.pending = s.output.map(|_| 0);
            if s.output.is_none() {
                // No stage of the pipeline declares `images_received`.
                return ChainStage::not_implemented(ChainStageId::Images);
            }
            s
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_ids_and_units_are_stable() {
        let ids: Vec<_> = ChainStageId::ALL.iter().map(|s| s.id()).collect();
        assert_eq!(
            ids,
            [
                "receiver",
                "demodulator",
                "frame-sync",
                "error-correction",
                "packets",
                "files",
                "images",
                "storage"
            ]
        );
        assert_eq!(ChainStageId::Receiver.unit(), "samples");
        assert_eq!(ChainStageId::Storage.unit(), "products");
    }

    #[test]
    fn a_stage_without_counters_is_not_counting() {
        let s = ChainStage::not_implemented(ChainStageId::Storage);
        assert_eq!(s.state, ChainState::NotImplemented);
        assert_eq!(s.input, None);
        assert_eq!(s.balanced(), None);
    }

    #[test]
    fn balance_needs_every_term() {
        let mut s = ChainStage::counting(ChainStageId::Packets);
        s.input = Some(10);
        s.output = Some(8);
        s.pending = Some(0);
        assert_eq!(s.balanced(), None, "losses not counted: unknown");
        s.lost = Some(vec![ChainReason {
            reason: "sequence_gap",
            count: 2,
        }]);
        assert_eq!(s.balanced(), Some(true));
        s.input = Some(11);
        assert_eq!(s.balanced(), Some(false));
    }
}
