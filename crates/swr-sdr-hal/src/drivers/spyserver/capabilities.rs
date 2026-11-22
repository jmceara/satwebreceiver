// SPDX-License-Identifier: GPL-3.0-or-later

//! Capabilities of a `SpyServer` receiver, from its `DEVICE_INFO` and the sample format of the
//! connection (`docs/hardware/spyserver.md#capabilities`).
//!
//! The server decimates: the sample rates are the maximum rate divided by two per stage, from the
//! minimum IQ decimation to the stage count. The gain is the server's index `0..=MaximumGainIndex`.
//! Protocol 2.0.1700 carries no bandwidth, AGC or Bias-T command: none is offered.

use swr_core::SampleFormat;

use crate::contract::{
    BiasTeeSupport, Capabilities, GainLevel, GainMode, GainModel, GainScale, GainStage, Hertz,
    SamplesPerSecond, StageGain, StreamFormat, StreamingChanges, ValueRange, ValueSet,
};

use super::protocol::DeviceInfo;

/// Name of the gain stage: the server's gain index.
pub(crate) const GAIN_STAGE: &str = "gain";

/// Bits of a sample format's components.
fn format_bits(format: SampleFormat) -> u8 {
    match format {
        SampleFormat::Cu8 => 8,
        SampleFormat::Cs16 => 16,
        SampleFormat::Cf32 => 32,
    }
}

/// The sample rates of the receiver, ascending.
pub(crate) fn rates(info: &DeviceInfo) -> Vec<SamplesPerSecond> {
    (info.min_decimation..=info.decimation_stages)
        .rev()
        .map(|d| SamplesPerSecond(info.rate(d)))
        .collect()
}

/// Whether the receiver has a gain to set (more than one index).
pub(crate) fn has_gain(info: &DeviceInfo) -> bool {
    info.max_gain_index >= 1
}

/// The gain mode of an index.
pub(crate) fn gain_mode(info: &DeviceInfo, index: u32) -> GainMode {
    if has_gain(info) {
        GainMode::Stages(vec![StageGain {
            stage: GAIN_STAGE.to_owned(),
            level: GainLevel::Index(index),
        }])
    } else {
        GainMode::Stages(Vec::new())
    }
}

/// The index a validated gain mode asks for; `current` when it names none.
pub(crate) fn wanted_index(gain: &GainMode, current: u32) -> u32 {
    match gain {
        GainMode::Stages(stages) => stages
            .iter()
            .find(|s| s.stage == GAIN_STAGE)
            .and_then(|s| match s.level {
                GainLevel::Index(index) => Some(index),
                GainLevel::Decibels(_) => None,
            })
            .unwrap_or(current),
        GainMode::Overall(_) | GainMode::Preset { .. } => current,
    }
}

/// Capabilities of a receiver streamed in `format`.
pub(crate) fn build(info: &DeviceInfo, format: SampleFormat) -> Capabilities {
    let mut gain = GainModel::default();
    if has_gain(info) {
        gain.stages.push(GainStage {
            name: GAIN_STAGE.to_owned(),
            scale: GainScale::Index {
                max: info.max_gain_index,
            },
        });
    }
    let bits = format_bits(format);
    Capabilities {
        revision: 1,
        frequencies: ValueSet::Ranges(vec![ValueRange::continuous(
            Hertz(u64::from(info.min_frequency)),
            Hertz(u64::from(info.max_frequency)),
        )]),
        sample_rates: ValueSet::List(rates(info)),
        bandwidths: None,
        gain,
        agc_modes: Vec::new(),
        bias_tee: BiasTeeSupport::Unsupported,
        temperature_sensor: false,
        formats: vec![StreamFormat {
            format,
            resolution_bits: Some(info.resolution_bits().map_or(bits, |r| r.min(bits))),
        }],
        streaming_changes: StreamingChanges {
            // The IQ centre and the gain change while the server streams; a new decimation would
            // change the rate under the reader.
            frequency: true,
            sample_rate: false,
            bandwidth: false,
            gain: true,
            agc: false,
            bias_tee: false,
        },
        device_settings: Vec::new(),
    }
}
