// SPDX-License-Identifier: GPL-3.0-or-later

//! Capabilities of a connected unit, built from its replies (tuner, gain table, EEPROM flag) and
//! from the tabulated facts of `docs/hardware/rtl-sdr.md#capabilities`, each with its source and
//! the date it was read. They depend on the direct sampling input, a device setting: the frequency
//! range of a sampling input is not the tuner's.

use swr_core::SampleFormat;

use crate::contract::{
    BiasTeeSupport, Capabilities, Decibels, DeviceSetting, GainModel, Hertz, SamplesPerSecond,
    SettingDescriptor, SettingKind, SettingValue, StreamFormat, StreamingChanges, ValueRange,
    ValueSet,
};

use super::library::{DirectSampling, Tuner};

/// Sample rates the library's resampler accepts: (225 kHz, 300 kHz] and (900 kHz, 3.2 MHz]
/// (`rtl-sdr.h`, `rtlsdr_set_sample_rate`; the header adds that samples may be lost above
/// 2.4 MS/s).
pub(crate) const RATE_RANGES: [(u64, u64); 2] = [(225_001, 300_000), (900_001, 3_200_000)];

/// Frequencies of a unit with an R820T tuner, in the normal input: 500 kHz – 1766 MHz (RTL-SDR
/// Blog V3 datasheet, read 2026-11-14; the R820T tunes from about 24 MHz, and below 24 MHz the
/// RTL-SDR Blog library switches to the Q-branch sampling input on its own, `rtlsdr_set_center_freq`
/// of release V1.4.0).
const R820T_FREQUENCIES: (u64, u64) = (500_000, 1_766_000_000);
/// Frequencies of a sampling input: the DDC frequency, 0 – 28.8 MHz (`rtl-sdr.h`,
/// `rtlsdr_set_direct_sampling`).
const SAMPLING_INPUT_FREQUENCIES: (u64, u64) = (0, 28_800_000);
/// Frequencies of any other tuner in the normal input: the range of the library call (`uint32_t`
/// hertz). No source documents those tuners; the tuner refuses what it cannot tune.
const LIBRARY_FREQUENCIES: (u64, u64) = (1, u32::MAX as u64);

/// Bandwidth setting of the R820T and R828D tuners offered (`r82xx_set_bandwidth`,
/// `tuner_r82xx.c` of release V1.4.0, read 2026-11-14): a request above 2.43 MHz and up to 6 MHz
/// selects the setting the code names "6 MHz", at the tuner's default intermediate frequency
/// (3.57 MHz). The 7 and 8 MHz settings move that frequency to 4.57 MHz, which puts the local
/// oscillator above the tuner's limit at the top of the declared range (measured on a unit: "No
/// valid PLL values for 1770570000 Hz" at 1766 MHz), so they are not offered; nor are the narrower
/// steps the code computes and does not report back. `None` lets the library follow the sample
/// rate.
pub(crate) const R82XX_BANDWIDTHS: [u64; 1] = [6_000_000];

/// Resolution of the RTL2832U converter (RTL-SDR Blog V3 datasheet: 8 bits).
const ADC_BITS: u8 = 8;

/// AGC modes: the tuner's AGC (`rtlsdr_set_tuner_gain_mode(0)`), the RTL2832's digital AGC
/// (`rtlsdr_set_agc_mode`) and both.
pub(crate) const AGC_TUNER: &str = "tuner";
pub(crate) const AGC_RTL: &str = "rtl";
pub(crate) const AGC_TUNER_RTL: &str = "tuner_rtl";

/// Device-specific settings, each a call of the header.
pub(crate) const PPM_KEY: &str = "frequency_correction";
pub(crate) const DIRECT_SAMPLING_KEY: &str = "direct_sampling";
pub(crate) const OFFSET_TUNING_KEY: &str = "offset_tuning";
pub(crate) const TEST_MODE_KEY: &str = "test_mode";
/// Bound of the frequency correction. The library takes any `int`; the bound is the driver's.
pub(crate) const PPM_LIMIT: i64 = 1_000;

/// Choices of `direct_sampling` (`rtlsdr_set_direct_sampling` 0, 1, 2).
pub(crate) const INPUT_NORMAL: &str = "normal";
pub(crate) const INPUT_I_BRANCH: &str = "i_branch";
pub(crate) const INPUT_Q_BRANCH: &str = "q_branch";

/// Limitation of the Bias-T of every unit.
const BIAS_TEE_RAW: &str = "Raw control of GPIO 0 of the RTL2832U (rtlsdr_set_bias_tee); the unit does not report whether it has a Bias-T. The RTL-SDR Blog V3 datasheet documents 4.5 V and about 180 mA on that pin; other boards may use the pin otherwise.";
/// Limitation added when the EEPROM forces the Bias-T on.
pub(crate) const BIAS_TEE_FORCED: &str = "Forced on by the unit's EEPROM (IR endpoint flag clear): the RTL-SDR Blog library keeps it on, and switching it off is refused.";

/// What the capabilities are built from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct UnitFacts {
    pub(crate) tuner: Tuner,
    /// Gain table of the tuner, in tenths of a decibel, as the library reports it.
    pub(crate) gains: Vec<i32>,
    pub(crate) bias_tee_forced: bool,
}

impl UnitFacts {
    /// The gain table, or `None` for a tuner whose table is the library's placeholder (FC2580 and
    /// unknown tuners: one value, 0, meaning "no gain values").
    pub(crate) fn gain_table(&self) -> Option<&[i32]> {
        let placeholder = matches!(self.tuner, Tuner::Fc2580 | Tuner::Unknown);
        (!placeholder && !self.gains.is_empty()).then_some(self.gains.as_slice())
    }

    /// Whether the tuner takes offset tuning: refused by the library for the R82xx tuners (and the
    /// RTL-SDR Blog library switches the Bias-T instead), meaningless without a tuner.
    pub(crate) fn offset_tuning(&self) -> bool {
        !self.tuner.is_r82xx() && self.tuner != Tuner::Unknown
    }

    /// Sampling inputs offered: without a tuner the library opens the unit on the I input and only
    /// the two sampling inputs remain.
    pub(crate) fn inputs(&self) -> Vec<DirectSampling> {
        if self.tuner == Tuner::Unknown {
            vec![DirectSampling::IBranch, DirectSampling::QBranch]
        } else {
            vec![
                DirectSampling::Off,
                DirectSampling::IBranch,
                DirectSampling::QBranch,
            ]
        }
    }

    /// The input the unit is on after `rtlsdr_open`.
    pub(crate) fn initial_input(&self) -> DirectSampling {
        if self.tuner == Tuner::Unknown {
            DirectSampling::IBranch
        } else {
            DirectSampling::Off
        }
    }
}

/// Name of an input in the `direct_sampling` setting.
pub(crate) fn input_name(input: DirectSampling) -> &'static str {
    match input {
        DirectSampling::Off => INPUT_NORMAL,
        DirectSampling::IBranch => INPUT_I_BRANCH,
        DirectSampling::QBranch => INPUT_Q_BRANCH,
    }
}

/// Input of a `direct_sampling` value.
pub(crate) fn input_of(name: &str) -> Option<DirectSampling> {
    match name {
        INPUT_NORMAL => Some(DirectSampling::Off),
        INPUT_I_BRANCH => Some(DirectSampling::IBranch),
        INPUT_Q_BRANCH => Some(DirectSampling::QBranch),
        _ => None,
    }
}

/// Decibels of a library gain value (tenths of a decibel).
#[allow(clippy::cast_precision_loss)] // the tables hold values below 500
pub(crate) fn decibels(tenths: i32) -> Decibels {
    Decibels(tenths as f32 / 10.0)
}

/// Library gain value (tenths of a decibel) of a decibel value of the table.
#[allow(clippy::cast_possible_truncation)] // a value of the table, checked by the validation
pub(crate) fn tenths(db: Decibels) -> i32 {
    (db.0 * 10.0).round() as i32
}

fn frequencies(facts: &UnitFacts, input: DirectSampling) -> ValueSet<Hertz> {
    let (min, max) = match (input, facts.tuner) {
        (DirectSampling::IBranch | DirectSampling::QBranch, _) => SAMPLING_INPUT_FREQUENCIES,
        (DirectSampling::Off, Tuner::R820t) => R820T_FREQUENCIES,
        (DirectSampling::Off, _) => LIBRARY_FREQUENCIES,
    };
    ValueSet::Ranges(vec![ValueRange::continuous(Hertz(min), Hertz(max))])
}

/// Capabilities of a unit on a sampling input, at a revision.
pub(crate) fn build(facts: &UnitFacts, input: DirectSampling, revision: u32) -> Capabilities {
    let table = facts.gain_table();
    let overall = table.map(|gains| {
        let mut values: Vec<Decibels> = gains.iter().map(|&g| decibels(g)).collect();
        values.sort_by(|a, b| a.0.total_cmp(&b.0));
        values.dedup();
        ValueSet::List(values)
    });
    let mut agc_modes = Vec::new();
    if table.is_some() {
        agc_modes.push(AGC_TUNER.to_owned());
    }
    agc_modes.push(AGC_RTL.to_owned());
    if table.is_some() {
        agc_modes.push(AGC_TUNER_RTL.to_owned());
    }
    let mut limitations = vec![BIAS_TEE_RAW.to_owned()];
    if facts.bias_tee_forced {
        limitations.push(BIAS_TEE_FORCED.to_owned());
    }
    let inputs: Vec<String> = facts
        .inputs()
        .into_iter()
        .map(|i| input_name(i).to_owned())
        .collect();
    let mut device_settings = vec![
        SettingDescriptor {
            key: PPM_KEY.to_owned(),
            label: "Frequency correction (ppm)".to_owned(),
            kind: SettingKind::Integer {
                min: -PPM_LIMIT,
                max: PPM_LIMIT,
                step: 1,
            },
            default: SettingValue::Integer(0),
        },
        SettingDescriptor {
            key: DIRECT_SAMPLING_KEY.to_owned(),
            label: "Sampling input".to_owned(),
            kind: SettingKind::Choice(inputs),
            default: SettingValue::Choice(input_name(facts.initial_input()).to_owned()),
        },
    ];
    if facts.offset_tuning() {
        device_settings.push(SettingDescriptor {
            key: OFFSET_TUNING_KEY.to_owned(),
            label: "Offset tuning".to_owned(),
            kind: SettingKind::Bool,
            default: SettingValue::Bool(false),
        });
    }
    device_settings.push(SettingDescriptor {
        key: TEST_MODE_KEY.to_owned(),
        label: "Test mode (8-bit counter instead of samples)".to_owned(),
        kind: SettingKind::Bool,
        default: SettingValue::Bool(false),
    });
    Capabilities {
        revision,
        frequencies: frequencies(facts, input),
        sample_rates: ValueSet::Ranges(
            RATE_RANGES
                .iter()
                .map(|&(min, max)| {
                    ValueRange::continuous(SamplesPerSecond(min), SamplesPerSecond(max))
                })
                .collect(),
        ),
        bandwidths: facts
            .tuner
            .is_r82xx()
            .then(|| ValueSet::List(R82XX_BANDWIDTHS.iter().map(|&b| Hertz(b)).collect())),
        gain: GainModel {
            stages: Vec::new(),
            overall,
            presets: Vec::new(),
        },
        agc_modes,
        bias_tee: BiasTeeSupport::Supported {
            readback: false,
            voltage_mv: None,
            max_current_ma: None,
            limitations,
        },
        temperature_sensor: false,
        formats: vec![StreamFormat {
            format: SampleFormat::Cu8,
            resolution_bits: Some(ADC_BITS),
        }],
        streaming_changes: StreamingChanges {
            frequency: true,
            sample_rate: false,
            bandwidth: false,
            gain: true,
            agc: true,
            bias_tee: true,
        },
        device_settings,
    }
}

/// The value of a device setting in a set, or its default.
pub(crate) fn setting<'a>(
    settings: &'a [DeviceSetting],
    caps: &'a Capabilities,
    key: &str,
) -> Option<&'a SettingValue> {
    settings
        .iter()
        .rev()
        .find(|s| s.key == key)
        .map(|s| &s.value)
        .or_else(|| caps.device_setting(key).map(|d| &d.default))
}

/// The sampling input a set of device settings selects (the default when it names none).
pub(crate) fn requested_input(
    settings: &[DeviceSetting],
    caps: &Capabilities,
) -> Option<DirectSampling> {
    match setting(settings, caps, DIRECT_SAMPLING_KEY)? {
        SettingValue::Choice(name) => input_of(name),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::check_capabilities;
    use crate::drivers::rtlsdr::mock::R820T_GAINS;

    fn r820t() -> UnitFacts {
        UnitFacts {
            tuner: Tuner::R820t,
            gains: R820T_GAINS.to_vec(),
            bias_tee_forced: false,
        }
    }

    #[test]
    fn an_r820t_unit_has_its_range_gains_bandwidths_and_no_offset_tuning() {
        let caps = build(&r820t(), DirectSampling::Off, 1);
        assert_eq!(caps.frequencies.min(), Some(Hertz(500_000)));
        assert_eq!(caps.frequencies.max(), Some(Hertz(1_766_000_000)));
        let ValueSet::List(gains) = caps.gain.overall.clone().unwrap() else {
            unreachable!("a list")
        };
        assert_eq!(gains.len(), 29);
        assert_eq!(gains[0], Decibels(0.0));
        assert_eq!(gains[28], Decibels(49.6));
        assert_eq!(caps.agc_modes, vec!["tuner", "rtl", "tuner_rtl"]);
        assert_eq!(
            caps.bandwidths,
            Some(ValueSet::List(vec![Hertz(6_000_000)]))
        );
        assert!(caps.device_setting(OFFSET_TUNING_KEY).is_none());
        assert!(caps.device_setting(TEST_MODE_KEY).is_some());
        assert_eq!(caps.formats.len(), 1);
        assert_eq!(caps.formats[0].format, SampleFormat::Cu8);
        assert!(!caps.temperature_sensor);
        assert_eq!(check_capabilities(&caps), Vec::<String>::new());
    }

    #[test]
    fn the_rates_are_the_two_resampler_ranges() {
        let caps = build(&r820t(), DirectSampling::Off, 1);
        for rate in [225_001, 300_000, 900_001, 2_400_000, 3_200_000] {
            assert!(caps.sample_rates.contains(SamplesPerSecond(rate)), "{rate}");
        }
        for rate in [225_000, 300_001, 900_000, 3_200_001] {
            assert!(
                !caps.sample_rates.contains(SamplesPerSecond(rate)),
                "{rate}"
            );
        }
    }

    #[test]
    fn a_sampling_input_has_the_ddc_range() {
        for input in [DirectSampling::IBranch, DirectSampling::QBranch] {
            let caps = build(&r820t(), input, 2);
            assert_eq!(caps.frequencies.min(), Some(Hertz(0)));
            assert_eq!(caps.frequencies.max(), Some(Hertz(28_800_000)));
            assert_eq!(caps.revision, 2);
        }
    }

    #[test]
    fn tuners_without_a_gain_table_have_no_gain_and_no_tuner_agc() {
        for tuner in [Tuner::Fc2580, Tuner::Unknown] {
            let facts = UnitFacts {
                tuner,
                gains: vec![0],
                bias_tee_forced: false,
            };
            let caps = build(&facts, facts.initial_input(), 1);
            assert!(caps.gain.overall.is_none());
            assert_eq!(caps.agc_modes, vec!["rtl"]);
            assert!(caps.bandwidths.is_none());
            assert_eq!(check_capabilities(&caps), Vec::<String>::new());
        }
        let unknown = UnitFacts {
            tuner: Tuner::Unknown,
            gains: vec![0],
            bias_tee_forced: false,
        };
        let caps = build(&unknown, unknown.initial_input(), 1);
        assert_eq!(
            caps.device_setting(DIRECT_SAMPLING_KEY)
                .map(|d| d.kind.clone()),
            Some(SettingKind::Choice(vec![
                "i_branch".into(),
                "q_branch".into()
            ]))
        );
        assert!(caps.device_setting(OFFSET_TUNING_KEY).is_none());
        assert_eq!(caps.frequencies.max(), Some(Hertz(28_800_000)));
    }

    #[test]
    fn other_tuners_have_the_library_range_and_offset_tuning() {
        let facts = UnitFacts {
            tuner: Tuner::E4000,
            gains: vec![-10, 15, 40],
            bias_tee_forced: false,
        };
        let caps = build(&facts, DirectSampling::Off, 1);
        assert_eq!(caps.frequencies.min(), Some(Hertz(1)));
        assert_eq!(caps.frequencies.max(), Some(Hertz(4_294_967_295)));
        assert!(caps.device_setting(OFFSET_TUNING_KEY).is_some());
        assert!(caps.bandwidths.is_none());
        assert_eq!(
            caps.gain.overall,
            Some(ValueSet::List(vec![
                Decibels(-1.0),
                Decibels(1.5),
                Decibels(4.0)
            ]))
        );
    }

    #[test]
    fn the_bias_tee_is_raw_control_and_says_when_it_is_forced() {
        let caps = build(&r820t(), DirectSampling::Off, 1);
        let BiasTeeSupport::Supported {
            readback,
            voltage_mv,
            limitations,
            ..
        } = &caps.bias_tee
        else {
            unreachable!("declared")
        };
        assert!(!readback);
        assert_eq!(*voltage_mv, None, "the unit does not tell its board");
        assert_eq!(limitations.len(), 1);
        let forced = build(
            &UnitFacts {
                bias_tee_forced: true,
                ..r820t()
            },
            DirectSampling::Off,
            1,
        );
        assert!(matches!(
            forced.bias_tee,
            BiasTeeSupport::Supported { ref limitations, .. }
                if limitations.iter().any(|l| l == BIAS_TEE_FORCED)
        ));
    }

    #[test]
    fn gain_values_convert_both_ways() {
        for value in R820T_GAINS {
            assert_eq!(tenths(decibels(value)), value);
        }
        assert_eq!(tenths(Decibels(-9.9)), -99);
    }

    #[test]
    fn the_requested_input_comes_from_the_settings_or_the_default() {
        let caps = build(&r820t(), DirectSampling::Off, 1);
        assert_eq!(requested_input(&[], &caps), Some(DirectSampling::Off));
        let q = [DeviceSetting {
            key: DIRECT_SAMPLING_KEY.into(),
            value: SettingValue::Choice("q_branch".into()),
        }];
        assert_eq!(requested_input(&q, &caps), Some(DirectSampling::QBranch));
        for input in [
            DirectSampling::Off,
            DirectSampling::IBranch,
            DirectSampling::QBranch,
        ] {
            assert_eq!(input_of(input_name(input)), Some(input));
        }
        assert_eq!(input_of("both"), None);
    }
}
