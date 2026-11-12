// SPDX-License-Identifier: GPL-3.0-or-later

//! Capability profiles of the simulated driver. Two profiles exercise every branch of the
//! contract: `Full` declares every optional feature, `Minimal` none of them. The figures are
//! those of a simulated unit and imitate no real model.

use swr_core::SampleFormat;

use crate::contract::{
    BiasTeeSupport, Capabilities, Decibels, GainLevel, GainMode, GainModel, GainPreset, GainScale,
    GainStage, Hertz, SamplesPerSecond, SettingDescriptor, SettingKind, SettingValue, StageGain,
    StreamFormat, StreamingChanges, ValueRange, ValueSet,
};

/// Capability profile of a simulated unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Profile {
    /// Every optional feature: continuous ranges, settable bandwidth that depends on the sample
    /// rate (capability revisions), overall gain, two stages (decibels and index), a preset, AGC,
    /// Bias-T with read-back, a temperature sensor, the three sample formats, changes while
    /// streaming and device-specific settings.
    Full,
    /// No optional feature: discrete sample rates only, no bandwidth setting, a single gain stage
    /// with a discrete list, no AGC, no Bias-T, no temperature sensor, `cu8` only, only the
    /// frequency changes while streaming, no device-specific setting.
    Minimal,
}

impl Profile {
    /// Stable name of the profile (`full`, `minimal`).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Minimal => "minimal",
        }
    }
}

/// Lowest bandwidth of the full profile.
const FULL_MIN_BANDWIDTH: u64 = 200_000;
/// Highest sample rate of the full profile.
const FULL_MAX_RATE: u64 = 10_000_000;
/// Decibels per position of the full profile's `vga` index stage.
const VGA_DB_PER_STEP: f32 = 1.0;
/// Decibels per index of the full profile's `linearity` preset.
const PRESET_DB_PER_STEP: f32 = 2.0;

/// Device-specific setting keys of the full profile.
pub(crate) const PPM_KEY: &str = "ppm";
pub(crate) const NOISE_KEY: &str = "noise";

/// The capabilities of a profile. For the full profile the bandwidths depend on the sample rate
/// (`None`: not configured yet, the widest set).
#[allow(clippy::too_many_lines)] // two literal capability tables
pub(crate) fn capabilities(
    profile: Profile,
    rate: Option<SamplesPerSecond>,
    revision: u32,
) -> Capabilities {
    match profile {
        Profile::Full => {
            Capabilities {
                revision,
                frequencies: ValueSet::Ranges(vec![ValueRange::continuous(
                    Hertz(1_000_000),
                    Hertz(6_000_000_000),
                )]),
                sample_rates: ValueSet::Ranges(vec![ValueRange::continuous(
                    SamplesPerSecond(250_000),
                    SamplesPerSecond(FULL_MAX_RATE),
                )]),
                bandwidths: Some(ValueSet::Ranges(vec![ValueRange::continuous(
                    Hertz(FULL_MIN_BANDWIDTH),
                    Hertz(rate.map_or(FULL_MAX_RATE, |r| r.0)),
                )])),
                gain: GainModel {
                    stages: vec![
                        GainStage {
                            name: "lna".into(),
                            scale: GainScale::Decibels(ValueSet::Ranges(vec![
                                ValueRange::stepped(Decibels(0.0), Decibels(30.0), Decibels(1.0)),
                            ])),
                        },
                        GainStage {
                            name: "vga".into(),
                            scale: GainScale::Index { max: 15 },
                        },
                    ],
                    overall: Some(ValueSet::Ranges(vec![ValueRange::stepped(
                        Decibels(0.0),
                        Decibels(45.0),
                        Decibels(0.5),
                    )])),
                    presets: vec![GainPreset {
                        name: "linearity".into(),
                        max_index: 21,
                    }],
                },
                agc_modes: vec!["auto".into()],
                bias_tee: BiasTeeSupport::Supported {
                    readback: true,
                    voltage_mv: None,
                    max_current_ma: None,
                    limitations: vec!["Simulated: no power is delivered.".into()],
                },
                temperature_sensor: true,
                formats: vec![
                    StreamFormat {
                        format: SampleFormat::Cf32,
                        resolution_bits: None,
                    },
                    StreamFormat {
                        format: SampleFormat::Cs16,
                        resolution_bits: Some(16),
                    },
                    StreamFormat {
                        format: SampleFormat::Cu8,
                        resolution_bits: Some(8),
                    },
                ],
                streaming_changes: StreamingChanges {
                    frequency: true,
                    sample_rate: false,
                    bandwidth: true,
                    gain: true,
                    agc: true,
                    bias_tee: true,
                },
                device_settings: vec![
                    SettingDescriptor {
                        key: PPM_KEY.into(),
                        label: "Frequency correction (ppm)".into(),
                        kind: SettingKind::Integer {
                            min: -100,
                            max: 100,
                            step: 1,
                        },
                        default: SettingValue::Integer(0),
                    },
                    SettingDescriptor {
                        key: NOISE_KEY.into(),
                        label: "Noise floor".into(),
                        kind: SettingKind::Bool,
                        default: SettingValue::Bool(true),
                    },
                ],
            }
        }
        Profile::Minimal => Capabilities {
            revision,
            frequencies: ValueSet::Ranges(vec![ValueRange::continuous(
                Hertz(24_000_000),
                Hertz(1_700_000_000),
            )]),
            sample_rates: ValueSet::List(vec![
                SamplesPerSecond(250_000),
                SamplesPerSecond(1_000_000),
                SamplesPerSecond(2_000_000),
            ]),
            bandwidths: None,
            gain: GainModel {
                stages: vec![GainStage {
                    name: "tuner".into(),
                    scale: GainScale::Decibels(ValueSet::List(vec![
                        Decibels(0.0),
                        Decibels(10.0),
                        Decibels(20.0),
                        Decibels(30.0),
                        Decibels(40.0),
                    ])),
                }],
                overall: None,
                presets: Vec::new(),
            },
            agc_modes: Vec::new(),
            bias_tee: BiasTeeSupport::Unsupported,
            temperature_sensor: false,
            formats: vec![StreamFormat {
                format: SampleFormat::Cu8,
                resolution_bits: Some(8),
            }],
            streaming_changes: StreamingChanges {
                frequency: true,
                ..StreamingChanges::default()
            },
            device_settings: Vec::new(),
        },
    }
}

/// Tuning resolution of the full profile's simulated synthesizer: a frequency inside the
/// continuous range is accepted and tuned to the nearest multiple (the range bounds are
/// multiples, so the result stays inside).
const FULL_FREQUENCY_RESOLUTION: u64 = 10;

/// The frequency a unit of the profile really tunes for an accepted request. The minimal profile
/// tunes exactly.
pub(crate) fn applied_frequency(profile: Profile, requested: Hertz) -> Hertz {
    match profile {
        Profile::Full => {
            let r = FULL_FREQUENCY_RESOLUTION;
            Hertz(requested.0.saturating_add(r / 2) / r * r)
        }
        Profile::Minimal => requested,
    }
}

/// Bandwidth chosen by the driver when the caller lets it choose: 80 % of the sample rate, inside
/// the bandwidth set. `None` for a profile without bandwidth setting.
pub(crate) fn automatic_bandwidth(profile: Profile, rate: SamplesPerSecond) -> Option<Hertz> {
    match profile {
        Profile::Full => Some(Hertz((rate.0 / 5 * 4).clamp(FULL_MIN_BANDWIDTH, rate.0))),
        Profile::Minimal => None,
    }
}

/// Every stage of the model at its lowest level.
pub(crate) fn lowest_stages(model: &GainModel) -> Vec<StageGain> {
    model
        .stages
        .iter()
        .map(|s| StageGain {
            stage: s.name.clone(),
            level: match &s.scale {
                GainScale::Decibels(set) => GainLevel::Decibels(set.min().unwrap_or(Decibels(0.0))),
                GainScale::Index { .. } => GainLevel::Index(0),
            },
        })
        .collect()
}

/// Gain in decibels that the generator applies for a gain mode.
#[allow(clippy::cast_precision_loss)] // indexes are small
pub(crate) fn gain_db(mode: &GainMode) -> f32 {
    match mode {
        GainMode::Overall(db) => db.0,
        GainMode::Stages(stages) => stages
            .iter()
            .map(|s| match s.level {
                GainLevel::Decibels(db) => db.0,
                GainLevel::Index(i) => i as f32 * VGA_DB_PER_STEP,
            })
            .sum(),
        GainMode::Preset { index, .. } => *index as f32 * PRESET_DB_PER_STEP,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_full_profile_declares_every_feature_and_format() {
        let caps = capabilities(Profile::Full, None, 1);
        assert!(caps.has_bias_tee());
        assert!(caps.temperature_sensor && caps.bandwidths.is_some());
        assert!(!caps.agc_modes.is_empty() && caps.gain.overall.is_some());
        for format in [SampleFormat::Cu8, SampleFormat::Cs16, SampleFormat::Cf32] {
            assert!(caps.supports_format(format));
        }
        for d in &caps.device_settings {
            assert!(d.accepts(&d.default));
        }
    }

    #[test]
    fn the_minimal_profile_declares_no_optional_feature() {
        let caps = capabilities(Profile::Minimal, None, 1);
        assert!(!caps.has_bias_tee());
        assert!(!caps.temperature_sensor);
        assert!(caps.agc_modes.is_empty() && caps.bandwidths.is_none());
        assert!(matches!(caps.sample_rates, ValueSet::List(_)));
        assert_eq!(caps.formats.len(), 1);
    }

    #[test]
    fn full_bandwidths_follow_the_sample_rate() {
        let caps = capabilities(Profile::Full, Some(SamplesPerSecond(1_000_000)), 2);
        let bandwidths = caps.bandwidths.unwrap_or(ValueSet::List(Vec::new()));
        assert_eq!(bandwidths.max(), Some(Hertz(1_000_000)));
        assert_eq!(
            automatic_bandwidth(Profile::Full, SamplesPerSecond(1_000_000)),
            Some(Hertz(800_000))
        );
        assert_eq!(
            automatic_bandwidth(Profile::Full, SamplesPerSecond(250_000)),
            Some(Hertz(200_000))
        );
    }

    #[test]
    fn the_full_profile_quantizes_the_frequency_inside_its_range() {
        assert_eq!(
            applied_frequency(Profile::Full, Hertz(137_100_004)),
            Hertz(137_100_000)
        );
        assert_eq!(
            applied_frequency(Profile::Full, Hertz(137_100_005)),
            Hertz(137_100_010)
        );
        let caps = capabilities(Profile::Full, None, 1);
        for f in [caps.frequencies.min(), caps.frequencies.max()]
            .into_iter()
            .flatten()
        {
            assert_eq!(applied_frequency(Profile::Full, f), f);
            assert!(
                caps.frequencies
                    .contains(applied_frequency(Profile::Full, f))
            );
        }
        assert_eq!(
            applied_frequency(Profile::Minimal, Hertz(137_100_004)),
            Hertz(137_100_004)
        );
    }

    #[test]
    fn gain_modes_map_to_decibels() {
        assert!((gain_db(&GainMode::Overall(Decibels(12.5))) - 12.5).abs() < f32::EPSILON);
        let stages = GainMode::Stages(vec![
            StageGain {
                stage: "lna".into(),
                level: GainLevel::Decibels(Decibels(10.0)),
            },
            StageGain {
                stage: "vga".into(),
                level: GainLevel::Index(5),
            },
        ]);
        assert!((gain_db(&stages) - 15.0).abs() < f32::EPSILON);
        let preset = GainMode::Preset {
            name: "linearity".into(),
            index: 3,
        };
        assert!((gain_db(&preset) - 6.0).abs() < f32::EPSILON);
    }
}
