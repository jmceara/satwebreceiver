// SPDX-License-Identifier: GPL-3.0-or-later

//! The signal chain of the receptions (task 413), composition root side: the layout of each
//! protocol's pipeline (which stage plays which role of the chain), the source the API reads
//! ([`swr_api::ChainSource`]) and the measurements `chain.<stage>_<in|out|lost>` that feed the
//! history (task 406). The numbers are derived from counters the stages and the engine already
//! keep ([`swr_pipeline::derive_chain`]); nothing here touches the data path.
//! `docs/modules/swr-pipeline.md#signal-chain`.

use std::sync::Arc;

use swr_api::{ChainSource, InstanceChain};
use swr_monitor::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Reading, SourceFailure, Value,
};
use swr_pipeline::{
    Chain, ChainLayout, ChainStageId, InstanceManager, PipelineMetrics, Pipelines, Role, RoleSpec,
    derive_chain,
};

const fn role(
    role: Role,
    stages: &'static [&'static str],
    frames_from: Option<&'static str>,
) -> RoleSpec {
    RoleSpec {
        role,
        stages,
        frames_from,
    }
}

/// GOES HRIT: `convert` takes the samples; `rate` to `soft-symbols` demodulate; frame
/// synchronization, error correction (frames from the synchronizer), packets and files (which
/// also counts the images).
const GOES: ChainLayout = ChainLayout {
    pipeline: swr_plugin_goes_hrit::PIPELINE_ID,
    roles: &[
        role(Role::Receiver, &["convert"], None),
        role(Role::Demodulator, &["rate", "soft-symbols"], None),
        role(Role::FrameSync, &["frame-sync"], None),
        role(
            Role::ErrorCorrection,
            &["error-correction"],
            Some("frame-sync"),
        ),
        role(Role::Packets, &["packets"], None),
        role(Role::Files, &["files"], None),
        role(Role::Images, &["files"], None),
        role(Role::Storage, &[], None),
    ],
};

/// Meteor LRPT: synchronization and correction are one stage (`link`), so the chain has no
/// separate frame synchronization.
const METEOR: ChainLayout = ChainLayout {
    pipeline: swr_plugin_meteor_lrpt::PIPELINE_ID,
    roles: &[
        role(Role::Receiver, &["convert"], None),
        role(Role::Demodulator, &["demod"], None),
        role(Role::ErrorCorrection, &["link"], None),
        role(Role::Packets, &["packets"], None),
        role(Role::Images, &["images"], None),
        role(Role::Storage, &[], None),
    ],
};

/// `HimawariCast`: the demodulator stage also synchronizes the frames.
const HIMAWARI: ChainLayout = ChainLayout {
    pipeline: swr_plugin_himawaricast::PIPELINE_ID,
    roles: &[
        role(Role::Receiver, &["convert"], None),
        role(Role::Demodulator, &["demod"], None),
        role(Role::FrameSync, &["demod"], None),
        role(Role::ErrorCorrection, &["fec"], Some("demod")),
        role(Role::Packets, &["transport"], None),
        role(Role::Files, &["products"], None),
        role(Role::Images, &["products"], None),
        role(Role::Storage, &[], None),
    ],
};

/// The layouts of the protocols the application has.
pub const LAYOUTS: [ChainLayout; 3] = [GOES, METEOR, HIMAWARI];

/// The layout of the pipeline definition `pipeline`.
#[must_use]
pub fn layout_of(pipeline: &str) -> Option<&'static ChainLayout> {
    LAYOUTS.iter().find(|l| l.pipeline == pipeline)
}

/// The chain of the pipeline `metrics` belongs to, if the protocol has a layout.
#[must_use]
pub fn chain_of(metrics: &PipelineMetrics) -> Option<Chain> {
    layout_of(&metrics.pipeline).map(|layout| derive_chain(metrics, layout))
}

/// The chains of every instance with a layout: the latest metrics of each pipeline, by source
/// device, matched to the instance that owns the pipeline.
pub struct ChainService {
    pipelines: Pipelines,
    instances: InstanceManager,
}

impl ChainService {
    /// The service over the application's pipelines and instances.
    #[must_use]
    pub fn new(pipelines: Pipelines, instances: InstanceManager) -> Self {
        Self {
            pipelines,
            instances,
        }
    }
}

impl ChainSource for ChainService {
    fn chains(&self) -> Vec<InstanceChain> {
        let snapshots = self.pipelines.snapshots();
        let mut chains: Vec<InstanceChain> = self
            .instances
            .views()
            .into_iter()
            .filter_map(|view| {
                let (_, metrics) = snapshots.iter().find(|(device, m)| {
                    *device == view.spec.source && m.pipeline == view.spec.pipeline
                })?;
                Some(InstanceChain {
                    instance: view.spec.name,
                    chain: chain_of(metrics)?,
                })
            })
            .collect();
        chains.sort_by(|a, b| a.instance.cmp(&b.instance));
        chains
    }
}

/// `(name, stage, which)` of the measurements: the stages every protocol shares, `in` and `out`,
/// and `lost` where a stage counts its losses. Names are a stable contract.
const MEASUREMENTS: [(&str, ChainStageId, &str); 16] = [
    ("chain.receiver_in", ChainStageId::Receiver, "in"),
    ("chain.receiver_out", ChainStageId::Receiver, "out"),
    ("chain.demodulator_in", ChainStageId::Demodulator, "in"),
    ("chain.demodulator_out", ChainStageId::Demodulator, "out"),
    ("chain.frame_sync_in", ChainStageId::FrameSync, "in"),
    ("chain.frame_sync_out", ChainStageId::FrameSync, "out"),
    (
        "chain.error_correction_in",
        ChainStageId::ErrorCorrection,
        "in",
    ),
    (
        "chain.error_correction_out",
        ChainStageId::ErrorCorrection,
        "out",
    ),
    (
        "chain.error_correction_lost",
        ChainStageId::ErrorCorrection,
        "lost",
    ),
    ("chain.packets_in", ChainStageId::Packets, "in"),
    ("chain.packets_out", ChainStageId::Packets, "out"),
    ("chain.packets_lost", ChainStageId::Packets, "lost"),
    ("chain.files_in", ChainStageId::Files, "in"),
    ("chain.files_out", ChainStageId::Files, "out"),
    ("chain.images_in", ChainStageId::Images, "in"),
    ("chain.images_out", ChainStageId::Images, "out"),
];

/// The chain counters as measurements (counters, with history), summed over the running
/// pipelines that have the stage and a value for it; unavailable otherwise, never zero.
pub struct ChainMeasurements {
    service: Arc<ChainService>,
}

impl ChainMeasurements {
    /// The measurements of `service`.
    #[must_use]
    pub fn new(service: Arc<ChainService>) -> Self {
        Self { service }
    }
}

/// The reading of each measurement from `chains`.
#[must_use]
#[allow(clippy::cast_precision_loss)] // counts far below 2^52
pub fn readings(chains: &[Chain]) -> Vec<Reading> {
    MEASUREMENTS
        .iter()
        .map(|&(name, id, which)| {
            let mut sum: Option<u64> = None;
            let mut derived = false;
            for stage in chains
                .iter()
                .filter(|c| c.running)
                .flat_map(|c| c.stages.iter())
                .filter(|s| s.stage == id)
            {
                let value = match which {
                    "in" => stage.input,
                    "out" => stage.output,
                    _ => stage.lost_total(),
                };
                if let Some(v) = value {
                    derived |= which == "out" && stage.out_derived;
                    sum = Some(sum.unwrap_or(0).saturating_add(v));
                }
            }
            sum.map_or_else(
                || Reading::unavailable(name),
                |v| {
                    // An `out` that is `in − lost` is calculated, not counted by the stage.
                    if derived {
                        Reading::calculated(name, Value::Number(v as f64))
                    } else {
                        Reading::measured(name, Value::Number(v as f64))
                    }
                },
            )
        })
        .collect()
}

impl MeasurementSource for ChainMeasurements {
    fn id(&self) -> &'static str {
        "chain"
    }

    fn group(&self) -> IntervalGroup {
        IntervalGroup::Fast
    }

    fn specs(&self) -> Vec<MeasurementSpec> {
        MEASUREMENTS
            .iter()
            .map(|&(name, id, _)| MeasurementSpec::new(name, id.unit(), true).counter())
            .collect()
    }

    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        let chains: Vec<Chain> = self.service.chains().into_iter().map(|c| c.chain).collect();
        Ok(readings(&chains))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_protocol_with_a_pipeline_has_a_layout_that_ends_with_storage() {
        for pipeline in [
            swr_plugin_goes_hrit::PIPELINE_ID,
            swr_plugin_meteor_lrpt::PIPELINE_ID,
            swr_plugin_himawaricast::PIPELINE_ID,
        ] {
            let layout = layout_of(pipeline).expect(pipeline);
            assert_eq!(layout.roles.first().map(|r| r.role), Some(Role::Receiver));
            assert_eq!(layout.roles.last().map(|r| r.role), Some(Role::Storage));
        }
        assert!(layout_of("no-such-pipeline").is_none());
    }

    #[test]
    fn measurement_names_follow_the_stage_ids() {
        for (name, id, which) in MEASUREMENTS {
            assert_eq!(
                name,
                format!("chain.{}_{which}", id.id().replace('-', "_")),
                "{name}"
            );
        }
    }

    #[test]
    fn without_a_running_chain_every_reading_is_unavailable() {
        let readings = readings(&[]);
        assert_eq!(readings.len(), MEASUREMENTS.len());
        assert!(readings.iter().all(|r| r.value.is_none()));
    }
}
