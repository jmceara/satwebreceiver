// SPDX-License-Identifier: GPL-3.0-or-later

//! Capabilities of a connected unit, built only from what its module answers. What a module does
//! not report is absent; nothing is taken from the name of a device
//! (`docs/hardware/soapysdr.md#capabilities`).

use swr_core::SampleFormat;

use crate::contract::{
    BiasTeeSupport, Capabilities, Decibels, GainModel, GainScale, GainStage, Hertz, RangeValue,
    SamplesPerSecond, StreamFormat, StreamingChanges, ValueRange, ValueSet,
};

use super::library::{LibResult, RawRange, SettingInfo, SoapyUnit, WireFormat};

/// The only AGC mode of the library's API (`setGainMode`): automatic, however the module does it.
pub(crate) const AGC_AUTO: &str = "auto";

/// Keys under which modules report the Bias-T of the receive port, compared exactly:
/// SoapyRTLSDR and SoapyAirspy (`biastee`), SoapySDRPlay3 (`biasT_ctrl`), SoapyBladeRF
/// (`biastee_rx`).
const BIAS_TEE_KEYS: [&str; 3] = ["biastee", "biasT_ctrl", "biastee_rx"];

/// Highest value taken from a module (1 THz): beyond it a reply is not a frequency or a rate.
const MAX_VALUE: f64 = 1e12;

/// The replies of a unit, as asked at Connect.
#[derive(Clone, Debug)]
pub(crate) struct Answers {
    pub(crate) formats: Vec<String>,
    pub(crate) frequencies: Vec<RawRange>,
    pub(crate) sample_rates: Vec<RawRange>,
    pub(crate) bandwidths: Vec<RawRange>,
    pub(crate) gain_elements: Vec<(String, RawRange)>,
    pub(crate) gain: RawRange,
    pub(crate) gain_mode: bool,
    pub(crate) settings: Vec<SettingInfo>,
}

/// Asks an open unit for everything the capabilities need.
pub(crate) fn ask<U: SoapyUnit>(unit: &U) -> LibResult<Answers> {
    Ok(Answers {
        formats: unit.stream_formats()?,
        frequencies: unit.frequency_ranges()?,
        sample_rates: unit.sample_rate_ranges()?,
        bandwidths: unit.bandwidth_ranges()?,
        gain_elements: unit.gain_elements()?,
        gain: unit.gain_range()?,
        gain_mode: unit.has_gain_mode()?,
        settings: unit.settings()?,
    })
}

/// The capabilities and what the driver needs to use them with the module's own names and values.
#[derive(Clone, Debug)]
pub(crate) struct Profile {
    pub(crate) capabilities: Capabilities,
    /// Module name of each gain stage, in the order of the capabilities.
    pub(crate) elements: Vec<String>,
    /// Discrete sample rates as reported (some are not whole numbers).
    exact_rates: Vec<f64>,
    /// Element format to request for each stream format of the capabilities.
    wire: Vec<(SampleFormat, WireFormat)>,
    /// The setting that switches the Bias-T of the receive port.
    pub(crate) bias_tee: Option<SettingInfo>,
    /// Other settings that feed power to a port: never offered, switched off at Connect.
    pub(crate) other_bias: Vec<SettingInfo>,
}

impl Profile {
    /// The rate to command for a rate of the capabilities.
    pub(crate) fn rate_command(&self, rate: SamplesPerSecond) -> f64 {
        self.exact_rates
            .iter()
            .copied()
            .find(|exact| whole(*exact) == Some(rate.0))
            .unwrap_or_else(|| to_f64(rate.0))
    }

    /// The element format that delivers a stream format.
    pub(crate) fn wire_format(&self, format: SampleFormat) -> Option<WireFormat> {
        self.wire
            .iter()
            .find(|(declared, _)| *declared == format)
            .map(|&(_, wire)| wire)
    }
}

/// A frequency or rate as the library takes it.
#[allow(clippy::cast_precision_loss)] // exact far beyond every declared range
pub(crate) fn to_f64(value: u64) -> f64 {
    value as f64
}

/// The nearest whole number of a reply; `None` for a value that is no frequency or rate.
pub(crate) fn whole(value: f64) -> Option<u64> {
    if !value.is_finite() || !(0.0..=MAX_VALUE).contains(&value) {
        return None;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // checked above
    Some(value.round() as u64)
}

/// A set of whole numbers from the ranges of a module: a list when every range holds one value.
/// Bounds are taken inside the reported range and never below `lowest`.
fn whole_set<T: RangeValue>(ranges: &[RawRange], lowest: u64, unit: fn(u64) -> T) -> ValueSet<T> {
    let mut found: Vec<(u64, u64, Option<u64>)> = Vec::new();
    for range in ranges {
        #[allow(clippy::float_cmp)] // a discrete value is a range with twice the same number
        let single = range.min == range.max;
        let bounds = if single {
            whole(range.min).map(|v| (v, v))
        } else {
            whole(range.min.max(to_f64(lowest)).ceil()).zip(whole(range.max.floor()))
        };
        let Some((min, mut max)) = bounds.filter(|(min, max)| *min >= lowest && min <= max) else {
            continue;
        };
        // A step counts only when it can be followed exactly from the lower bound.
        let step = whole(range.step).filter(|&step| {
            step > 1
                && (to_f64(step) - range.step).abs() < f64::EPSILON
                && (to_f64(min) - range.min).abs() < f64::EPSILON
        });
        if let Some(step) = step {
            max = min + (max - min) / step * step;
        }
        found.push((min, max, step));
    }
    found.sort_unstable();
    found.dedup();
    if found.iter().all(|(min, max, _)| min == max) {
        return ValueSet::List(found.iter().map(|&(min, ..)| unit(min)).collect());
    }
    ValueSet::Ranges(
        found
            .into_iter()
            .map(|(min, max, step)| ValueRange {
                min: unit(min),
                max: unit(max),
                step: step.map(unit),
            })
            .collect(),
    )
}

/// A gain range; `None` when the module reports nothing that can be set.
#[allow(clippy::cast_possible_truncation)] // gains in decibels; the contract holds `f32`
fn decibels(range: RawRange) -> Option<ValueSet<Decibels>> {
    let RawRange { min, max, step } = range;
    if !(min.is_finite() && max.is_finite() && min < max) {
        return None;
    }
    let stepped = step.is_finite() && step > 0.0 && step <= max - min;
    let range = if stepped {
        let steps = ((max - min) / step + 1e-6).floor();
        ValueRange::stepped(
            Decibels(min as f32),
            Decibels((min + steps * step) as f32),
            Decibels(step as f32),
        )
    } else {
        ValueRange::continuous(Decibels(min as f32), Decibels(max as f32))
    };
    Some(ValueSet::Ranges(vec![range]))
}

/// Stable `snake_case` stage name of a gain element, different from those already used.
fn stage_name(element: &str, used: &[GainStage]) -> String {
    let mut name: String = element
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    if name.is_empty() {
        "gain".clone_into(&mut name);
    }
    let base = name.clone();
    let mut next = 2;
    while used.iter().any(|stage| stage.name == name) {
        name = format!("{base}_{next}");
        next += 1;
    }
    name
}

/// Stream formats in the driver's order of preference: `cf32` first, whose full scale is ±1 in
/// every module, while the full scale of an integer format is the module's. A module that
/// delivers none of the formats of the contract but `CS8` is read in `CS8` and converted.
fn wire_formats(reported: &[String]) -> Vec<(SampleFormat, WireFormat)> {
    let has = |wire: WireFormat| reported.iter().any(|f| f == wire.name());
    let direct: Vec<_> = [
        (SampleFormat::Cf32, WireFormat::Cf32),
        (SampleFormat::Cs16, WireFormat::Cs16),
        (SampleFormat::Cu8, WireFormat::Cu8),
    ]
    .into_iter()
    .filter(|&(_, wire)| has(wire))
    .collect();
    if direct.is_empty() && has(WireFormat::Cs8) {
        return vec![(SampleFormat::Cs16, WireFormat::Cs8)];
    }
    direct
}

/// Builds the capabilities from the replies of a unit.
pub(crate) fn build(answers: &Answers) -> Profile {
    let mut stages: Vec<GainStage> = Vec::new();
    let mut elements = Vec::new();
    for (element, range) in &answers.gain_elements {
        if let Some(set) = decibels(*range) {
            stages.push(GainStage {
                name: stage_name(element, &stages),
                scale: GainScale::Decibels(set),
            });
            elements.push(element.clone());
        }
    }
    let bandwidths = whole_set(&answers.bandwidths, 1, Hertz);
    let wire = wire_formats(&answers.formats);
    let is_bias = |s: &&SettingInfo| s.is_bool && s.key.to_ascii_lowercase().contains("bias");
    let bias_tee = answers
        .settings
        .iter()
        .filter(is_bias)
        .find(|s| BIAS_TEE_KEYS.contains(&s.key.as_str()))
        .cloned();
    let other_bias = answers
        .settings
        .iter()
        .filter(is_bias)
        .filter(|s| Some(*s) != bias_tee.as_ref())
        .cloned()
        .collect();
    let capabilities = Capabilities {
        revision: 1,
        frequencies: whole_set(&answers.frequencies, 0, Hertz),
        sample_rates: whole_set(&answers.sample_rates, 1, SamplesPerSecond),
        bandwidths: (!bandwidths.is_empty()).then_some(bandwidths),
        gain: GainModel {
            stages,
            overall: decibels(answers.gain),
            presets: Vec::new(),
        },
        agc_modes: if answers.gain_mode {
            vec![AGC_AUTO.to_owned()]
        } else {
            Vec::new()
        },
        bias_tee: if bias_tee.is_some() {
            BiasTeeSupport::Supported {
                readback: false,
                voltage_mv: None,
                max_current_ma: None,
                limitations: vec![
                    "Offered by the SoapySDR module of the device, which reports neither voltage nor current; whether the board has the circuit is not reported.".to_owned(),
                ],
            }
        } else {
            BiasTeeSupport::Unsupported
        },
        // Sensors have free names and units: none is taken for the temperature of the device.
        temperature_sensor: false,
        formats: wire
            .iter()
            .map(|&(format, _)| StreamFormat {
                format,
                resolution_bits: None,
            })
            .collect(),
        // The library's API has no query for this. Frequency, gain, AGC and settings are control
        // calls made beside the running stream; a module may restart its stream for a new rate or
        // bandwidth, so these two need a stopped stream.
        streaming_changes: StreamingChanges {
            frequency: true,
            sample_rate: false,
            bandwidth: false,
            gain: true,
            agc: true,
            bias_tee: true,
        },
        device_settings: Vec::new(),
    };
    Profile {
        capabilities,
        elements,
        exact_rates: answers
            .sample_rates
            .iter()
            .filter(|r| r.min.to_bits() == r.max.to_bits())
            .map(|r| r.min)
            .collect(),
        wire,
        bias_tee,
        other_bias,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::contract::check_capabilities;

    pub(crate) fn range(min: f64, max: f64) -> RawRange {
        RawRange {
            min,
            max,
            step: 0.0,
        }
    }

    fn setting(key: &str) -> SettingInfo {
        SettingInfo {
            key: key.to_owned(),
            is_bool: true,
            channel: false,
        }
    }

    /// The replies SoapyRTLSDR gives for an R820T unit, transcribed from its source
    /// (`Settings.cpp`, `Streaming.cpp`), not captured from a device.
    pub(crate) fn rtlsdr_module() -> Answers {
        Answers {
            formats: ["CS8", "CS16", "CF32"].map(str::to_owned).to_vec(),
            frequencies: vec![range(24e6, 1_764e6)],
            sample_rates: vec![range(225_001.0, 300_000.0), range(900_001.0, 3_200_000.0)],
            bandwidths: vec![range(0.0, 8e6)],
            gain_elements: vec![("TUNER".to_owned(), range(0.0, 49.6))],
            gain: range(0.0, 49.6),
            gain_mode: true,
            settings: vec![
                SettingInfo {
                    key: "direct_samp".to_owned(),
                    is_bool: false,
                    channel: false,
                },
                setting("offset_tune"),
                setting("biastee"),
            ],
        }
    }

    /// The least a module can report: one frequency range, one rate and one format.
    pub(crate) fn minimal_module() -> Answers {
        Answers {
            formats: vec!["CS8".to_owned(), "CS4".to_owned()],
            frequencies: vec![range(1e6, 2e6)],
            sample_rates: vec![range(48_000.0, 48_000.0)],
            bandwidths: Vec::new(),
            gain_elements: Vec::new(),
            gain: range(0.0, 0.0),
            gain_mode: false,
            settings: Vec::new(),
        }
    }

    #[test]
    fn the_replies_of_a_module_become_capabilities() {
        let profile = build(&rtlsdr_module());
        let caps = &profile.capabilities;
        assert_eq!(check_capabilities(caps), Vec::<String>::new());
        assert_eq!(caps.frequencies.min(), Some(Hertz(24_000_000)));
        assert!(caps.sample_rates.contains(SamplesPerSecond(2_400_000)));
        assert!(!caps.sample_rates.contains(SamplesPerSecond(500_000)));
        // A bandwidth of 0 is no bandwidth.
        let bandwidths = caps.bandwidths.as_ref().unwrap();
        assert_eq!(bandwidths.min(), Some(Hertz(1)));
        assert_eq!(caps.gain.stages.len(), 1);
        assert_eq!(caps.gain.stages[0].name, "tuner");
        assert_eq!(profile.elements, ["TUNER"]);
        assert!(caps.gain.overall.is_some());
        assert_eq!(caps.agc_modes, [AGC_AUTO]);
        assert!(matches!(
            caps.bias_tee,
            BiasTeeSupport::Supported {
                readback: false,
                voltage_mv: None,
                max_current_ma: None,
                ..
            }
        ));
        let formats: Vec<_> = caps.formats.iter().map(|f| f.format).collect();
        assert_eq!(formats, [SampleFormat::Cf32, SampleFormat::Cs16]);
        assert!(caps.formats.iter().all(|f| f.resolution_bits.is_none()));
        assert_eq!(caps.device_settings, Vec::new());
        assert!(!caps.temperature_sensor);
    }

    #[test]
    fn what_a_module_does_not_report_is_absent() {
        let profile = build(&minimal_module());
        let caps = &profile.capabilities;
        assert_eq!(check_capabilities(caps), Vec::<String>::new());
        assert_eq!(caps.bandwidths, None);
        assert_eq!(caps.gain, GainModel::default());
        assert_eq!(caps.agc_modes, Vec::<String>::new());
        assert_eq!(caps.bias_tee, BiasTeeSupport::Unsupported);
        assert_eq!(
            caps.sample_rates,
            ValueSet::List(vec![SamplesPerSecond(48_000)])
        );
        // CS8 is converted by the driver.
        assert_eq!(caps.formats[0].format, SampleFormat::Cs16);
        assert_eq!(
            profile.wire_format(SampleFormat::Cs16),
            Some(WireFormat::Cs8)
        );
        assert_eq!(profile.wire_format(SampleFormat::Cf32), None);
    }

    #[test]
    fn a_module_without_ranges_or_formats_fails_the_sanity_check() {
        // The replies of the library's own null device.
        let mut nothing = minimal_module();
        nothing.formats.clear();
        nothing.frequencies.clear();
        nothing.sample_rates.clear();
        assert_eq!(check_capabilities(&build(&nothing).capabilities).len(), 3);
    }

    #[test]
    fn discrete_rates_are_listed_and_commanded_exactly() {
        let mut answers = minimal_module();
        answers.sample_rates = vec![
            range(6_250_000.0 / 3.0, 6_250_000.0 / 3.0),
            range(1e6, 1e6),
            range(1e6, 1e6),
        ];
        let profile = build(&answers);
        assert_eq!(
            profile.capabilities.sample_rates,
            ValueSet::List(vec![
                SamplesPerSecond(1_000_000),
                SamplesPerSecond(2_083_333)
            ])
        );
        let command = profile.rate_command(SamplesPerSecond(2_083_333));
        assert!((command - 6_250_000.0 / 3.0).abs() < 1e-9);
        assert!((profile.rate_command(SamplesPerSecond(5)) - 5.0).abs() < 1e-9);
    }

    #[test]
    fn steps_are_followed_and_malformed_ranges_dropped() {
        let stepped = RawRange {
            min: 1_000.0,
            max: 2_100.0,
            step: 250.0,
        };
        let set = whole_set(&[stepped], 0, Hertz);
        assert!(set.contains(Hertz(1_750)) && !set.contains(Hertz(1_800)));
        assert_eq!(set.max(), Some(Hertz(2_000)), "the last step inside");
        let malformed = [
            range(f64::NAN, f64::NAN),
            range(5.0, 1.0),
            range(1.0, f64::INFINITY),
            range(1.2, 1.8),
        ];
        assert!(whole_set(&malformed, 0, Hertz).is_empty());
        // A transverter offset can give a negative lower bound.
        let set = whole_set(&[range(-10.0, 10.5)], 0, Hertz);
        assert_eq!((set.min(), set.max()), (Some(Hertz(0)), Some(Hertz(10))));

        assert_eq!(decibels(range(f64::NAN, f64::NAN)), None);
        assert_eq!(decibels(range(3.0, 3.0)), None);
        let set = decibels(RawRange {
            min: -3.0,
            max: 6.2,
            step: 0.5,
        })
        .unwrap();
        assert!(set.contains(Decibels(5.5)) && !set.contains(Decibels(5.7)));
        assert_eq!(set.max(), Some(Decibels(6.0)));
    }

    #[test]
    fn stage_names_are_stable_and_unique() {
        let mut answers = minimal_module();
        answers.gain_elements = ["LNA", "lna", "IF Amp", "", "FIXED"]
            .map(|name| {
                let max = if name == "FIXED" { 0.0 } else { 10.0 };
                (name.to_owned(), range(0.0, max))
            })
            .to_vec();
        let profile = build(&answers);
        let names: Vec<_> = profile
            .capabilities
            .gain
            .stages
            .iter()
            .map(|s| s.name.as_str())
            .collect();
        assert_eq!(names, ["lna", "lna_2", "if_amp", "gain"]);
        assert_eq!(profile.elements, ["LNA", "lna", "IF Amp", ""]);
    }

    #[test]
    fn only_a_receive_bias_tee_setting_is_offered() {
        let with = |settings: Vec<SettingInfo>| {
            build(&Answers {
                settings,
                ..minimal_module()
            })
        };
        for key in BIAS_TEE_KEYS {
            assert!(with(vec![setting(key)]).capabilities.has_bias_tee());
        }
        // SoapyHackRF and SoapyBladeRF: the power of the transmit side is not offered.
        for key in ["bias_tx", "biastee_tx"] {
            let profile = with(vec![setting(key)]);
            assert!(!profile.capabilities.has_bias_tee());
            assert_eq!(profile.other_bias, [setting(key)]);
        }
        let mut text = setting("biastee");
        text.is_bool = false;
        assert!(!with(vec![text]).capabilities.has_bias_tee());
    }
}
