// SPDX-License-Identifier: GPL-3.0-or-later

//! Capabilities of a connected unit, built from its replies and from the tabulated facts of
//! `docs/hardware/airspy.md#capabilities` (each with its source and the date it was read).

use swr_core::SampleFormat;

use crate::contract::{
    BiasTeeSupport, Capabilities, GainModel, GainPreset, GainScale, GainStage, Hertz,
    SamplesPerSecond, SettingDescriptor, SettingKind, SettingValue, StreamFormat, StreamingChanges,
    ValueRange, ValueSet,
};

use super::model::{Identity, Model};

/// Gain stages, as the library names them, with the highest value the library applies
/// (`airspy.c` clamps the LNA at 14, the mixer and the VGA at 15).
pub(crate) const LNA: &str = "lna";
pub(crate) const MIXER: &str = "mixer";
pub(crate) const VGA: &str = "vga";
pub(crate) const STAGES: [(&str, u8); 3] = [(LNA, 14), (MIXER, 15), (VGA, 15)];

/// Gain presets of the library (`airspy_set_linearity_gain`, `airspy_set_sensitivity_gain`), 0..21.
pub(crate) const LINEARITY: &str = "linearity";
pub(crate) const SENSITIVITY: &str = "sensitivity";
pub(crate) const PRESET_MAX: u8 = 21;

/// AGC modes: the per-stage switches of the library (`airspy_set_lna_agc`, `airspy_set_mixer_agc`).
pub(crate) const AGC_LNA: &str = "lna";
pub(crate) const AGC_MIXER: &str = "mixer";
pub(crate) const AGC_LNA_MIXER: &str = "lna_mixer";

/// Device-specific setting: 12-bit sample packing on the USB link (`airspy_set_packing`).
pub(crate) const PACKING_KEY: &str = "packing";

/// Lowest tunable frequency (library header and Airspy R2 and Mini product pages: 24 MHz).
const FREQUENCY_MIN: u64 = 24_000_000;
/// Highest tunable frequency of the Airspy R0/R2 (Airspy R2 product page: 1700 MHz).
const AIRSPY_FREQUENCY_MAX: u64 = 1_700_000_000;
/// Highest tunable frequency of the Airspy Mini (Airspy Mini product page, read 2026-11-12:
/// "Continuous 24 – 1700 MHz native RX range").
const MINI_FREQUENCY_MAX: u64 = 1_700_000_000;
/// Highest frequency the library header documents for `airspy_set_freq` (1.75 GHz): the range of
/// a unit the driver does not recognize.
const LIBRARY_FREQUENCY_MAX: u64 = 1_750_000_000;

/// Bias-T output voltage of the Airspy R2 (product page: 4.5 V).
const AIRSPY_BIAS_TEE_MV: u32 = 4_500;
/// Bias-T output voltage of the Airspy Mini (product page, read 2026-11-12: 4.5 V, software
/// switchable; current not stated).
const MINI_BIAS_TEE_MV: u32 = 4_500;

/// Resolution of the converter (Airspy R2 and Mini product pages: 12-bit ADC).
const ADC_BITS: u8 = 12;

/// Stream formats in the driver's order of preference: `cf32` first, the lower measured cost to
/// the canonical processing format (`docs/hardware/airspy.md#sample-type`).
pub(crate) const FORMATS: [SampleFormat; 2] = [SampleFormat::Cf32, SampleFormat::Cs16];

/// Capabilities of a unit from its identification and the sample rates it reported. Functions the
/// firmware does not support ([`Identity::firmware_limitations`]) are left out.
pub(crate) fn build(identity: &Identity, rates: &[u32]) -> Capabilities {
    let mut sample_rates: Vec<SamplesPerSecond> = rates
        .iter()
        .filter(|&&r| r > 0)
        .map(|&r| SamplesPerSecond(u64::from(r)))
        .collect();
    sample_rates.sort_unstable();
    sample_rates.dedup();

    let (frequency_max, bias_tee) = match identity.model {
        Model::Airspy => (
            AIRSPY_FREQUENCY_MAX,
            BiasTeeSupport::Supported {
                readback: false,
                voltage_mv: Some(AIRSPY_BIAS_TEE_MV),
                max_current_ma: None,
                limitations: vec![
                    "The voltage is documented for the Airspy R2; the firmware does not tell an R0 from an R2.".to_owned(),
                ],
            },
        ),
        Model::AirspyMini => (
            MINI_FREQUENCY_MAX,
            BiasTeeSupport::Supported {
                readback: false,
                voltage_mv: Some(MINI_BIAS_TEE_MV),
                max_current_ma: None,
                limitations: Vec::new(),
            },
        ),
        // Not documented for an unrecognized unit: the Bias-T is declared absent.
        Model::Unrecognized => (LIBRARY_FREQUENCY_MAX, BiasTeeSupport::Unsupported),
    };

    Capabilities {
        revision: 1,
        frequencies: ValueSet::Ranges(vec![ValueRange::continuous(
            Hertz(FREQUENCY_MIN),
            Hertz(frequency_max),
        )]),
        sample_rates: ValueSet::List(sample_rates),
        bandwidths: None,
        gain: GainModel {
            stages: STAGES
                .iter()
                .map(|&(name, max)| GainStage {
                    name: name.to_owned(),
                    scale: GainScale::Index {
                        max: u32::from(max),
                    },
                })
                .collect(),
            overall: None,
            presets: [LINEARITY, SENSITIVITY]
                .iter()
                .map(|&name| GainPreset {
                    name: name.to_owned(),
                    max_index: u32::from(PRESET_MAX),
                })
                .collect(),
        },
        agc_modes: [AGC_LNA, AGC_MIXER, AGC_LNA_MIXER]
            .iter()
            .map(|&m| m.to_owned())
            .collect(),
        bias_tee,
        temperature_sensor: false,
        formats: FORMATS
            .iter()
            .map(|&format| StreamFormat {
                format,
                resolution_bits: Some(ADC_BITS),
            })
            .collect(),
        streaming_changes: StreamingChanges {
            frequency: true,
            sample_rate: false,
            bandwidth: false,
            gain: true,
            agc: true,
            bias_tee: true,
        },
        device_settings: if identity.supports_packing() {
            vec![SettingDescriptor {
                key: PACKING_KEY.to_owned(),
                label: "USB sample packing (12-bit)".to_owned(),
                kind: SettingKind::Bool,
                default: SettingValue::Bool(false),
            }]
        } else {
            Vec::new()
        },
    }
}

/// The AGC switches of a mode: (LNA, mixer).
pub(crate) fn agc_switches(mode: Option<&str>) -> (bool, bool) {
    match mode {
        Some(AGC_LNA) => (true, false),
        Some(AGC_MIXER) => (false, true),
        Some(AGC_LNA_MIXER) => (true, true),
        _ => (false, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::check_capabilities;
    use crate::drivers::airspy::model::identify;

    fn airspy() -> Identity {
        identify(0, "AIRSPY", "AirSpy NOS v1.0.0-rc10-3-g7120e77 2018-04-28")
    }

    fn mini() -> Identity {
        identify(0, "AIRSPY", "AirSpy MINI v1.0.0-rc10-6-g4008185 2020-05-08")
    }

    #[test]
    fn the_mini_has_its_own_rates_range_and_bias_tee() {
        let caps = build(&mini(), &[6_000_000, 3_000_000]);
        assert_eq!(
            caps.sample_rates,
            ValueSet::List(vec![
                SamplesPerSecond(3_000_000),
                SamplesPerSecond(6_000_000)
            ])
        );
        assert_eq!(caps.frequencies.min(), Some(Hertz(FREQUENCY_MIN)));
        assert_eq!(caps.frequencies.max(), Some(Hertz(MINI_FREQUENCY_MAX)));
        assert!(matches!(
            &caps.bias_tee,
            BiasTeeSupport::Supported {
                readback: false,
                voltage_mv: Some(4_500),
                max_current_ma: None,
                limitations,
            } if limitations.is_empty()
        ));
        assert!(caps.device_setting(PACKING_KEY).is_some());
        assert_ne!(caps, build(&airspy(), &[10_000_000, 2_500_000]));
        assert_eq!(check_capabilities(&caps), Vec::<String>::new());
    }

    #[test]
    fn packing_is_left_out_when_the_firmware_lacks_it() {
        let old = identify(0, "AIRSPY", "AirSpy MINI v1.0.0-rc5 2015-01-01");
        let caps = build(&old, &[6_000_000, 3_000_000]);
        assert_eq!(caps.device_settings, Vec::new());
        assert_eq!(check_capabilities(&caps), Vec::<String>::new());
    }

    #[test]
    fn the_rates_come_from_the_unit_sorted_and_unique() {
        let caps = build(&airspy(), &[10_000_000, 2_500_000, 10_000_000, 0]);
        assert_eq!(
            caps.sample_rates,
            ValueSet::List(vec![
                SamplesPerSecond(2_500_000),
                SamplesPerSecond(10_000_000)
            ])
        );
        let other = build(&airspy(), &[6_000_000, 3_000_000]);
        assert_eq!(
            other.sample_rates,
            ValueSet::List(vec![
                SamplesPerSecond(3_000_000),
                SamplesPerSecond(6_000_000)
            ])
        );
        assert_eq!(check_capabilities(&caps), Vec::<String>::new());
    }

    #[test]
    fn an_empty_rate_list_is_reported_as_such_and_fails_the_sanity_check() {
        let caps = build(&airspy(), &[]);
        assert!(caps.sample_rates.is_empty());
        assert_ne!(check_capabilities(&caps), Vec::<String>::new());
    }

    #[test]
    fn the_airspy_has_its_documented_range_and_bias_tee() {
        let caps = build(&airspy(), &[10_000_000]);
        assert_eq!(caps.frequencies.max(), Some(Hertz(AIRSPY_FREQUENCY_MAX)));
        assert_eq!(caps.frequencies.min(), Some(Hertz(FREQUENCY_MIN)));
        assert!(matches!(
            caps.bias_tee,
            BiasTeeSupport::Supported {
                readback: false,
                voltage_mv: Some(4_500),
                max_current_ma: None,
                ..
            }
        ));
        assert!(!caps.temperature_sensor);
        assert!(caps.bandwidths.is_none());
        assert!(caps.gain.overall.is_none());
    }

    #[test]
    fn an_unrecognized_unit_has_no_bias_tee_and_the_library_range() {
        let caps = build(
            &identify(0, "AIRSPY", "Custom firmware v1.0.0"),
            &[6_000_000],
        );
        assert_eq!(caps.bias_tee, BiasTeeSupport::Unsupported);
        assert_eq!(caps.frequencies.max(), Some(Hertz(LIBRARY_FREQUENCY_MAX)));
        assert_eq!(check_capabilities(&caps), Vec::<String>::new());
    }

    #[test]
    fn stages_presets_and_agc_are_those_of_the_library() {
        let caps = build(&airspy(), &[10_000_000]);
        let stages: Vec<_> = caps
            .gain
            .stages
            .iter()
            .map(|s| (s.name.as_str(), s.scale.clone()))
            .collect();
        assert_eq!(
            stages,
            vec![
                (LNA, GainScale::Index { max: 14 }),
                (MIXER, GainScale::Index { max: 15 }),
                (VGA, GainScale::Index { max: 15 }),
            ]
        );
        assert_eq!(caps.gain.preset(LINEARITY).map(|p| p.max_index), Some(21));
        assert_eq!(caps.gain.preset(SENSITIVITY).map(|p| p.max_index), Some(21));
        assert_eq!(caps.agc_modes, vec!["lna", "mixer", "lna_mixer"]);
        assert_eq!(agc_switches(Some(AGC_LNA_MIXER)), (true, true));
        assert_eq!(agc_switches(Some(AGC_MIXER)), (false, true));
        assert_eq!(agc_switches(None), (false, false));
        assert_eq!(
            caps.device_setting(PACKING_KEY).map(|d| &d.kind),
            Some(&SettingKind::Bool)
        );
    }
}
