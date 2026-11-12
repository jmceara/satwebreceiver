// SPDX-License-Identifier: GPL-3.0-or-later

//! Negative cases generated from the capabilities a unit declares (task 039): a value just outside
//! each limit, a value between the steps of each discrete setting, an unknown name for each named
//! setting and each feature the unit declares absent. No knowledge of any driver: the same
//! generator serves every driver of the contract suite.

use swr_core::SampleFormat;

use crate::contract::{
    AgcSetting, Capabilities, Command, Decibels, DeviceSetting, DeviceSettings, GainLevel,
    GainMode, GainScale, Hertz, SamplesPerSecond, SettingKind, SettingValue, StageGain, ValueSet,
};

/// What a negative case must give.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expected {
    /// `sdr.out_of_range`: a value outside the declared limits.
    OutOfRange,
    /// `sdr.unsupported`: a feature the unit declares absent.
    Unsupported,
}

/// A command owned by a negative case.
#[derive(Clone, Debug, PartialEq)]
pub enum CaseCommand {
    /// `Configure`.
    Configure(DeviceSettings),
    /// `SetFrequency`.
    Frequency(Hertz),
    /// `SetSampleRate`.
    SampleRate(SamplesPerSecond),
    /// `SetBandwidth`.
    Bandwidth(Option<Hertz>),
    /// `SetGain`.
    Gain(GainMode),
    /// `SetAGC`.
    Agc(AgcSetting),
    /// `SetBiasTee`.
    BiasTee(bool),
}

impl CaseCommand {
    /// The command as the validator sees it.
    #[must_use]
    pub fn as_command(&self) -> Command<'_> {
        match self {
            Self::Configure(s) => Command::Configure(s),
            Self::Frequency(f) => Command::Frequency(*f),
            Self::SampleRate(r) => Command::SampleRate(*r),
            Self::Bandwidth(b) => Command::Bandwidth(*b),
            Self::Gain(g) => Command::Gain(g),
            Self::Agc(a) => Command::Agc(a),
            Self::BiasTee(b) => Command::BiasTee(*b),
        }
    }
}

/// One command the unit must refuse.
#[derive(Clone, Debug, PartialEq)]
pub struct NegativeCase {
    /// What the case tries, for the report.
    pub what: String,
    /// The command.
    pub command: CaseCommand,
    /// The error kind it must give.
    pub expected: Expected,
}

/// Integers just outside a set and, for discrete sets, between two accepted values.
fn invalid_integers<T: crate::contract::RangeValue>(
    set: &ValueSet<T>,
    get: impl Fn(T) -> u64,
    make: impl Fn(u64) -> T,
) -> Vec<(T, &'static str)> {
    let mut candidates = Vec::new();
    if let Some(min) = set.min().map(&get)
        && min > 0
    {
        candidates.push((make(min - 1), "just below the lowest"));
    }
    if let Some(max) = set.max().map(&get)
        && max < u64::MAX
    {
        candidates.push((make(max + 1), "just above the highest"));
    }
    match set {
        ValueSet::Ranges(ranges) => {
            for r in ranges {
                if let Some(step) = r.step.map(&get)
                    && step > 1
                    && get(r.min).saturating_add(1) < get(r.max)
                {
                    candidates.push((make(get(r.min) + 1), "between two steps"));
                }
            }
        }
        ValueSet::List(values) => {
            let mut sorted: Vec<u64> = values.iter().map(|v| get(*v)).collect();
            sorted.sort_unstable();
            sorted.dedup();
            if let [a, b, ..] = sorted[..]
                && b - a > 1
            {
                candidates.push((make(a + (b - a) / 2), "between two listed values"));
            }
        }
    }
    candidates.retain(|(v, _)| !set.contains(*v));
    candidates
}

/// Gains just outside a decibel set and between two of its steps or listed values.
fn invalid_decibels(set: &ValueSet<Decibels>) -> Vec<(Decibels, &'static str)> {
    let mut candidates = Vec::new();
    if let Some(min) = set.min() {
        candidates.push((Decibels(min.0 - 1.0), "below the lowest"));
    }
    if let Some(max) = set.max() {
        candidates.push((Decibels(max.0 + 1.0), "above the highest"));
    }
    match set {
        ValueSet::Ranges(ranges) => {
            for r in ranges {
                if let Some(step) = r.step
                    && step.0 > 0.0
                    && r.min.0 + step.0 <= r.max.0
                {
                    candidates.push((Decibels(r.min.0 + step.0 / 2.0), "between two steps"));
                }
            }
        }
        ValueSet::List(values) => {
            let mut sorted: Vec<f32> = values.iter().map(|v| v.0).collect();
            sorted.sort_by(f32::total_cmp);
            if let [a, b, ..] = sorted[..]
                && b > a
            {
                candidates.push((Decibels(a + (b - a) / 2.0), "between two listed values"));
            }
        }
    }
    candidates.push((Decibels(f32::NAN), "not a number"));
    candidates.retain(|(v, _)| !set.contains(*v));
    candidates
}

/// Values a device-specific setting refuses.
fn invalid_setting_values(kind: &SettingKind) -> Vec<(SettingValue, &'static str)> {
    let mut values = Vec::new();
    match kind {
        SettingKind::Bool => values.push((SettingValue::Integer(1), "of another type")),
        SettingKind::Integer { min, max, step } => {
            values.push((
                SettingValue::Integer(min.saturating_sub(1)),
                "below the lowest",
            ));
            values.push((
                SettingValue::Integer(max.saturating_add(1)),
                "above the highest",
            ));
            if *step > 1 && min.saturating_add(1) < *max {
                values.push((SettingValue::Integer(min + 1), "between two steps"));
            }
            values.push((SettingValue::Bool(true), "of another type"));
        }
        SettingKind::Float { min, max } => {
            values.push((SettingValue::Float(min - 1.0), "below the lowest"));
            values.push((SettingValue::Float(max + 1.0), "above the highest"));
            values.push((SettingValue::Float(f64::NAN), "not a number"));
        }
        SettingKind::Choice(choices) => {
            let mut unknown = String::from("not_a_choice");
            while choices.contains(&unknown) {
                unknown.push('_');
            }
            values.push((SettingValue::Choice(unknown), "not one of the choices"));
        }
    }
    values
}

/// A name none of `names` has.
fn unknown_name<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let names: Vec<&str> = names.collect();
    let mut name = String::from("not_declared");
    while names.contains(&name.as_str()) {
        name.push('_');
    }
    name
}

/// Every negative case of a unit, from its capabilities and a valid baseline set.
#[must_use]
#[allow(clippy::too_many_lines)] // one block per setting, read in sequence
pub fn negative_cases(caps: &Capabilities, base: &DeviceSettings) -> Vec<NegativeCase> {
    let mut cases = Vec::new();
    let mut add = |what: String, command: CaseCommand, expected: Expected| {
        cases.push(NegativeCase {
            what,
            command,
            expected,
        });
    };
    let configure = |change: &dyn Fn(&mut DeviceSettings)| {
        let mut settings = base.clone();
        change(&mut settings);
        CaseCommand::Configure(settings)
    };

    for (f, how) in invalid_integers(&caps.frequencies, |h| h.0, Hertz) {
        add(
            format!("frequency {f} ({how})"),
            CaseCommand::Frequency(f),
            Expected::OutOfRange,
        );
        add(
            format!("configure with frequency {f} ({how})"),
            configure(&|s| s.frequency = f),
            Expected::OutOfRange,
        );
    }
    for (r, how) in invalid_integers(&caps.sample_rates, |r| r.0, SamplesPerSecond) {
        add(
            format!("sample rate {r} ({how})"),
            CaseCommand::SampleRate(r),
            Expected::OutOfRange,
        );
        add(
            format!("configure with sample rate {r} ({how})"),
            configure(&|s| s.sample_rate = r),
            Expected::OutOfRange,
        );
    }
    if let Some(set) = &caps.bandwidths {
        for (b, how) in invalid_integers(set, |h| h.0, Hertz) {
            add(
                format!("bandwidth {b} ({how})"),
                CaseCommand::Bandwidth(Some(b)),
                Expected::OutOfRange,
            );
        }
    } else {
        for b in [None, Some(Hertz(1_000_000))] {
            add(
                format!("bandwidth {b:?} without bandwidth setting"),
                CaseCommand::Bandwidth(b),
                Expected::Unsupported,
            );
        }
        add(
            "configure with a bandwidth without bandwidth setting".into(),
            configure(&|s| s.bandwidth = Some(Hertz(1_000_000))),
            Expected::Unsupported,
        );
    }

    match &caps.gain.overall {
        Some(set) => {
            for (db, how) in invalid_decibels(set) {
                let gain = GainMode::Overall(db);
                add(
                    format!("overall gain {db} ({how})"),
                    CaseCommand::Gain(gain.clone()),
                    Expected::OutOfRange,
                );
                add(
                    format!("configure with overall gain {db} ({how})"),
                    configure(&|s| s.gain = gain.clone()),
                    Expected::OutOfRange,
                );
            }
        }
        None => add(
            "overall gain without an overall range".into(),
            CaseCommand::Gain(GainMode::Overall(Decibels(0.0))),
            Expected::Unsupported,
        ),
    }
    let stage = |name: &str, level| {
        GainMode::Stages(vec![StageGain {
            stage: name.to_owned(),
            level,
        }])
    };
    if caps.gain.stages.is_empty() {
        add(
            "a gain stage without stages".into(),
            CaseCommand::Gain(stage("absent_stage", GainLevel::Index(0))),
            Expected::Unsupported,
        );
    } else {
        let unknown = unknown_name(caps.gain.stages.iter().map(|s| s.name.as_str()));
        add(
            format!("unknown gain stage {unknown}"),
            CaseCommand::Gain(stage(&unknown, GainLevel::Index(0))),
            Expected::OutOfRange,
        );
    }
    for declared in &caps.gain.stages {
        let name = declared.name.as_str();
        match &declared.scale {
            GainScale::Decibels(set) => {
                for (db, how) in invalid_decibels(set) {
                    let gain = stage(name, GainLevel::Decibels(db));
                    add(
                        format!("stage {name} at {db} ({how})"),
                        CaseCommand::Gain(gain.clone()),
                        Expected::OutOfRange,
                    );
                    add(
                        format!("configure with stage {name} at {db} ({how})"),
                        configure(&|s| s.gain = gain.clone()),
                        Expected::OutOfRange,
                    );
                }
                add(
                    format!("stage {name} given an index"),
                    CaseCommand::Gain(stage(name, GainLevel::Index(0))),
                    Expected::OutOfRange,
                );
            }
            GainScale::Index { max } => {
                if let Some(above) = max.checked_add(1) {
                    let gain = stage(name, GainLevel::Index(above));
                    add(
                        format!("stage {name} at index {above}"),
                        CaseCommand::Gain(gain.clone()),
                        Expected::OutOfRange,
                    );
                    add(
                        format!("configure with stage {name} at index {above}"),
                        configure(&|s| s.gain = gain.clone()),
                        Expected::OutOfRange,
                    );
                }
                add(
                    format!("stage {name} given decibels"),
                    CaseCommand::Gain(stage(name, GainLevel::Decibels(Decibels(0.0)))),
                    Expected::OutOfRange,
                );
            }
        }
    }
    if caps.gain.presets.is_empty() {
        add(
            "a gain preset without presets".into(),
            CaseCommand::Gain(GainMode::Preset {
                name: "absent_preset".into(),
                index: 0,
            }),
            Expected::Unsupported,
        );
    } else {
        let unknown = unknown_name(caps.gain.presets.iter().map(|p| p.name.as_str()));
        add(
            format!("unknown gain preset {unknown}"),
            CaseCommand::Gain(GainMode::Preset {
                name: unknown,
                index: 0,
            }),
            Expected::OutOfRange,
        );
    }
    for preset in &caps.gain.presets {
        if let Some(above) = preset.max_index.checked_add(1) {
            add(
                format!("preset {} at index {above}", preset.name),
                CaseCommand::Gain(GainMode::Preset {
                    name: preset.name.clone(),
                    index: above,
                }),
                Expected::OutOfRange,
            );
        }
    }

    if caps.agc_modes.is_empty() {
        let agc = AgcSetting::Mode("auto".into());
        add(
            "an AGC mode without AGC".into(),
            CaseCommand::Agc(agc.clone()),
            Expected::Unsupported,
        );
        add(
            "configure with an AGC mode without AGC".into(),
            configure(&|s| s.agc = agc.clone()),
            Expected::Unsupported,
        );
    } else {
        let unknown = unknown_name(caps.agc_modes.iter().map(String::as_str));
        add(
            format!("unknown AGC mode {unknown}"),
            CaseCommand::Agc(AgcSetting::Mode(unknown)),
            Expected::OutOfRange,
        );
    }

    if !caps.has_bias_tee() {
        for enabled in [true, false] {
            add(
                format!("Bias-T {enabled} without Bias-T"),
                CaseCommand::BiasTee(enabled),
                Expected::Unsupported,
            );
        }
        add(
            "configure with the Bias-T on without Bias-T".into(),
            configure(&|s| s.bias_tee = true),
            Expected::Unsupported,
        );
    }

    for format in [SampleFormat::Cu8, SampleFormat::Cs16, SampleFormat::Cf32] {
        if !caps.supports_format(format) {
            add(
                format!("configure in the undeclared format {format}"),
                configure(&|s| s.format = format),
                Expected::OutOfRange,
            );
        }
    }

    let setting = |key: &str, value: SettingValue| {
        configure(&|s| {
            s.device_settings = vec![DeviceSetting {
                key: key.to_owned(),
                value: value.clone(),
            }];
        })
    };
    if caps.device_settings.is_empty() {
        add(
            "a device setting without device settings".into(),
            setting("absent_setting", SettingValue::Bool(true)),
            Expected::Unsupported,
        );
    } else {
        let unknown = unknown_name(caps.device_settings.iter().map(|d| d.key.as_str()));
        add(
            format!("unknown device setting {unknown}"),
            setting(&unknown, SettingValue::Bool(true)),
            Expected::OutOfRange,
        );
    }
    for descriptor in &caps.device_settings {
        for (value, how) in invalid_setting_values(&descriptor.kind) {
            if !descriptor.accepts(&value) {
                add(
                    format!("device setting {} = {value:?} ({how})", descriptor.key),
                    setting(&descriptor.key, value),
                    Expected::OutOfRange,
                );
            }
        }
    }
    cases
}
