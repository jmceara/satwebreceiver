// SPDX-License-Identifier: GPL-3.0-or-later

//! Capabilities of an `rtl_tcp` server, from its greeting (tuner, gain count), the source's options
//! and the facts of the RTL2832U and librtlsdr (`docs/hardware/rtl-tcp.md#capabilities`).
//!
//! The protocol carries no reply, so nothing else can be read from the server: whatever the
//! greeting does not say is either a documented fact of the library the server runs or left out.

use swr_core::SampleFormat;

use crate::contract::{
    BiasTeeSupport, Capabilities, Decibels, DeviceSetting, GainModel, GainScale, GainStage, Hertz,
    SamplesPerSecond, SettingDescriptor, SettingKind, SettingValue, StreamFormat, StreamingChanges,
    ValueRange, ValueSet,
};

use super::protocol::{Greeting, Tuner};

/// Sample rates the library accepts: (225 kHz, 300 kHz] and (900 kHz, 3.2 MHz]
/// (`rtlsdr_set_sample_rate` of `librtlsdr.c`, osmocom and RTL-SDR Blog, read 2026-11-21; the same
/// fact as `docs/hardware/rtl-sdr.md#capabilities`).
const RATE_RANGES: [(u64, u64); 2] = [(225_001, 300_000), (900_001, 3_200_000)];
/// Frequencies of an R820T in the normal input: 500 kHz – 1766 MHz (RTL-SDR Blog V3 datasheet, as
/// `docs/hardware/rtl-sdr.md#capabilities`).
const R820T_FREQUENCIES: (u64, u64) = (500_000, 1_766_000_000);
/// Frequencies of a sampling input: 0 – 28.8 MHz (`rtl-sdr.h`, `rtlsdr_set_direct_sampling`).
const SAMPLING_INPUT_FREQUENCIES: (u64, u64) = (0, 28_800_000);
/// Frequencies of any other tuner: the range of the command (`u32` hertz).
const COMMAND_FREQUENCIES: (u64, u64) = (1, u32::MAX as u64);
/// Resolution of the RTL2832U converter.
const ADC_BITS: u8 = 8;

/// Gain tables of `rtlsdr_get_tuner_gains` (`librtlsdr.c`, osmocom and RTL-SDR Blog master, read
/// 2026-11-21, identical in both), tenths of a decibel. FC2580 and unknown tuners have a
/// placeholder table (one value, 0, "no gain values") and are left out.
const E4000_GAINS: [i32; 14] = [
    -10, 15, 40, 65, 90, 115, 140, 165, 190, 215, 240, 290, 340, 420,
];
const FC0012_GAINS: [i32; 5] = [-99, -40, 71, 179, 192];
const FC0013_GAINS: [i32; 23] = [
    -99, -73, -65, -63, -60, -58, -54, 58, 61, 63, 65, 67, 68, 70, 71, 179, 181, 182, 184, 186,
    188, 191, 197,
];
pub(crate) const R82XX_GAINS: [i32; 29] = [
    0, 9, 14, 27, 37, 77, 87, 125, 144, 157, 166, 197, 207, 229, 254, 280, 297, 328, 338, 364, 372,
    386, 402, 421, 434, 439, 445, 480, 496,
];

/// AGC modes: the tuner's AGC (command 0x03 with 0), the RTL2832's digital AGC (0x08) and both.
pub(crate) const AGC_TUNER: &str = "tuner";
pub(crate) const AGC_RTL: &str = "rtl";
pub(crate) const AGC_TUNER_RTL: &str = "tuner_rtl";

/// Name of the gain stage of a server whose table is not known (gain by index, command 0x0d).
pub(crate) const INDEX_STAGE: &str = "tuner";

/// Device-specific settings, the same keys as the RTL-SDR driver.
pub(crate) const PPM_KEY: &str = "frequency_correction";
pub(crate) const DIRECT_SAMPLING_KEY: &str = "direct_sampling";
pub(crate) const OFFSET_TUNING_KEY: &str = "offset_tuning";
pub(crate) const TEST_MODE_KEY: &str = "test_mode";
/// Bound of the frequency correction (the driver's, as the RTL-SDR driver).
pub(crate) const PPM_LIMIT: i64 = 1_000;

/// Choices of `direct_sampling` (command 0x09 with 0, 1, 2).
pub(crate) const INPUT_NORMAL: &str = "normal";
pub(crate) const INPUT_I_BRANCH: &str = "i_branch";
pub(crate) const INPUT_Q_BRANCH: &str = "q_branch";

/// Source option: the operator declares that the server accepts the Bias-T command (ADR-034
/// decision 1).
pub(crate) const BIAS_TEE_OPTION: &str = "rtltcp.biasTeeFork";

/// Limitation of a declared Bias-T.
const BIAS_TEE_DECLARED: &str = "Declared by the operator in the source options: command 0x0e switches GPIO 0 of the RTL2832U on the server. rtl_tcp sends no reply, so the state shown is the last one commanded; a server that does not know the command ignores it silently.";

/// The sampling inputs of `rtlsdr_set_direct_sampling`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Input {
    Normal,
    IBranch,
    QBranch,
}

impl Input {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Normal => INPUT_NORMAL,
            Self::IBranch => INPUT_I_BRANCH,
            Self::QBranch => INPUT_Q_BRANCH,
        }
    }

    pub(crate) fn of(name: &str) -> Option<Self> {
        match name {
            INPUT_NORMAL => Some(Self::Normal),
            INPUT_I_BRANCH => Some(Self::IBranch),
            INPUT_Q_BRANCH => Some(Self::QBranch),
            _ => None,
        }
    }

    /// Parameter of command 0x09.
    pub(crate) fn code(self) -> u32 {
        match self {
            Self::Normal => 0,
            Self::IBranch => 1,
            Self::QBranch => 2,
        }
    }
}

/// How the gain of a server is set.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum GainTable {
    /// The tuner's table, in tenths of a decibel, ascending (command 0x04).
    Decibels(Vec<i32>),
    /// Only indices `0..count` of the server's table (command 0x0d): the tuner's table is not
    /// known, or its length differs from the gain count of the greeting.
    Index(u32),
    /// No gain values (placeholder table, or a gain count below 2).
    None,
}

/// What the capabilities are built from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ServerFacts {
    pub(crate) greeting: Greeting,
    /// Whether the operator declared that the server accepts the Bias-T command.
    pub(crate) bias_tee_declared: bool,
}

impl ServerFacts {
    /// The facts of a greeting and the source's options.
    pub(crate) fn new(greeting: Greeting, options: &[DeviceSetting]) -> Self {
        let bias_tee_declared = options
            .iter()
            .any(|o| o.key == BIAS_TEE_OPTION && o.value == SettingValue::Bool(true));
        Self {
            greeting,
            bias_tee_declared,
        }
    }

    /// The gain table: the tuner's when its length matches the gain count of the greeting,
    /// otherwise indices only.
    pub(crate) fn gain_table(&self) -> GainTable {
        let count = self.greeting.gain_count;
        let known: Option<&[i32]> = match self.greeting.tuner {
            Tuner::E4000 => Some(&E4000_GAINS),
            Tuner::Fc0012 => Some(&FC0012_GAINS),
            Tuner::Fc0013 => Some(&FC0013_GAINS),
            Tuner::R820t | Tuner::R828d => Some(&R82XX_GAINS),
            Tuner::Fc2580 | Tuner::Unknown | Tuner::Other(_) => None,
        };
        match known {
            Some(table) if usize::try_from(count).is_ok_and(|c| c == table.len()) => {
                GainTable::Decibels(table.to_vec())
            }
            _ if count >= 2 && !matches!(self.greeting.tuner, Tuner::Fc2580 | Tuner::Unknown) => {
                GainTable::Index(count)
            }
            _ => GainTable::None,
        }
    }

    /// Whether the tuner takes offset tuning (not the R82xx, meaningless without a tuner).
    pub(crate) fn offset_tuning(&self) -> bool {
        !self.greeting.tuner.is_r82xx() && self.greeting.tuner != Tuner::Unknown
    }

    /// Sampling inputs offered: a dongle without an identified tuner runs on the I input only
    /// (librtlsdr opens it there).
    pub(crate) fn inputs(&self) -> Vec<Input> {
        if self.greeting.tuner == Tuner::Unknown {
            vec![Input::IBranch, Input::QBranch]
        } else {
            vec![Input::Normal, Input::IBranch, Input::QBranch]
        }
    }

    /// The input the server's dongle is on before any command (`rtl_tcp` without `-D`).
    pub(crate) fn initial_input(&self) -> Input {
        if self.greeting.tuner == Tuner::Unknown {
            Input::IBranch
        } else {
            Input::Normal
        }
    }
}

/// Decibels of a table value (tenths of a decibel).
#[allow(clippy::cast_precision_loss)] // the tables hold values below 500
pub(crate) fn decibels(tenths: i32) -> Decibels {
    Decibels(tenths as f32 / 10.0)
}

/// Table value (tenths of a decibel) of a decibel value of the table.
#[allow(clippy::cast_possible_truncation)] // a value of the table, checked by the validation
pub(crate) fn tenths(db: Decibels) -> i32 {
    (db.0 * 10.0).round() as i32
}

fn frequencies(facts: &ServerFacts, input: Input) -> ValueSet<Hertz> {
    let (min, max) = match (input, facts.greeting.tuner) {
        (Input::IBranch | Input::QBranch, _) => SAMPLING_INPUT_FREQUENCIES,
        (Input::Normal, Tuner::R820t) => R820T_FREQUENCIES,
        (Input::Normal, _) => COMMAND_FREQUENCIES,
    };
    ValueSet::Ranges(vec![ValueRange::continuous(Hertz(min), Hertz(max))])
}

/// Capabilities of a server on a sampling input, at a revision.
pub(crate) fn build(facts: &ServerFacts, input: Input, revision: u32) -> Capabilities {
    let table = facts.gain_table();
    let mut gain = GainModel::default();
    match &table {
        GainTable::Decibels(values) => {
            gain.overall = Some(ValueSet::List(
                values.iter().map(|&g| decibels(g)).collect(),
            ));
        }
        GainTable::Index(count) => gain.stages.push(GainStage {
            name: INDEX_STAGE.to_owned(),
            scale: GainScale::Index { max: count - 1 },
        }),
        GainTable::None => {}
    }
    let has_gain = table != GainTable::None;
    let mut agc_modes = Vec::new();
    if has_gain {
        agc_modes.push(AGC_TUNER.to_owned());
    }
    agc_modes.push(AGC_RTL.to_owned());
    if has_gain {
        agc_modes.push(AGC_TUNER_RTL.to_owned());
    }
    let inputs = facts.inputs().iter().map(|i| i.name().to_owned()).collect();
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
            default: SettingValue::Choice(facts.initial_input().name().to_owned()),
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
        // The protocol has no bandwidth command: the server's library follows the sample rate.
        bandwidths: None,
        gain,
        agc_modes,
        bias_tee: if facts.bias_tee_declared {
            BiasTeeSupport::Supported {
                readback: false,
                voltage_mv: None,
                max_current_ma: None,
                limitations: vec![BIAS_TEE_DECLARED.to_owned()],
            }
        } else {
            BiasTeeSupport::Unsupported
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
pub(crate) fn requested_input(settings: &[DeviceSetting], caps: &Capabilities) -> Option<Input> {
    match setting(settings, caps, DIRECT_SAMPLING_KEY)? {
        SettingValue::Choice(name) => Input::of(name),
        _ => None,
    }
}
