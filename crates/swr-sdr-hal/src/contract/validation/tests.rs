// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the validator: property-based (random capability sets and commands, seeded so that a
//! failure is reproducible: accepted if and only if inside the declared limits), the sanity check
//! and the wrapper (a refused command never reaches the driver).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::contract::{
    BiasTeeSupport, Celsius, ConnectionState, Decibels, GainLevel, GainModel, GainPreset,
    GainStage, LossCounter, SettingDescriptor, SettingValue, StageGain, StreamFormat,
    StreamingChanges, TemperatureReading, ValueRange,
};
use crate::registry::DriverId;

/// `SplitMix64`: a small seeded generator, enough to draw capability sets and commands.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }

    fn chance(&mut self) -> bool {
        self.next() & 1 == 1
    }

    /// A value in `[lo, hi]`.
    fn between(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.below(hi - lo + 1)
    }
}

/// A random, well-formed set of integers: one or two ranges (continuous or stepped) or a list.
fn integer_set(rng: &mut Rng) -> ValueSet<u64> {
    if rng.chance() {
        let n = rng.between(1, 4);
        ValueSet::List((0..n).map(|_| rng.between(1, 1_000)).collect())
    } else {
        let ranges = (0..rng.between(1, 2))
            .map(|_| {
                let min = rng.between(1, 900);
                let max = min + rng.below(100);
                if rng.chance() {
                    ValueRange::continuous(min, max)
                } else {
                    ValueRange::stepped(min, max, rng.between(1, 10))
                }
            })
            .collect();
        ValueSet::Ranges(ranges)
    }
}

fn map_set<T: Copy>(set: &ValueSet<u64>, f: impl Fn(u64) -> T) -> ValueSet<T> {
    match set {
        ValueSet::List(v) => ValueSet::List(v.iter().map(|x| f(*x)).collect()),
        ValueSet::Ranges(r) => ValueSet::Ranges(
            r.iter()
                .map(|r| ValueRange {
                    min: f(r.min),
                    max: f(r.max),
                    step: r.step.map(&f),
                })
                .collect(),
        ),
    }
}

/// Independent oracle: whether an integer belongs to the set, computed without `ValueSet`.
fn oracle(set: &ValueSet<u64>, v: u64) -> bool {
    match set {
        ValueSet::List(values) => values.contains(&v),
        ValueSet::Ranges(ranges) => ranges.iter().any(|r| {
            r.min <= v
                && v <= r.max
                && r.step
                    .is_none_or(|s| s == 0 || (v - r.min).is_multiple_of(s))
        }),
    }
}

#[allow(clippy::cast_precision_loss)] // small integers
fn db(v: u64) -> Decibels {
    Decibels(v as f32)
}

impl RangeValue for u64 {
    fn on_step(min: Self, step: Self, value: Self) -> bool {
        step == 0 || (value - min).is_multiple_of(step)
    }
}

struct Drawn {
    caps: Capabilities,
    frequencies: ValueSet<u64>,
    rates: ValueSet<u64>,
    bandwidths: Option<ValueSet<u64>>,
    overall: Option<ValueSet<u64>>,
    stage: Option<ValueSet<u64>>,
}

fn draw(rng: &mut Rng) -> Drawn {
    let frequencies = integer_set(rng);
    let rates = integer_set(rng);
    let bandwidths = rng.chance().then(|| integer_set(rng));
    let overall = rng.chance().then(|| integer_set(rng));
    let stage = rng.chance().then(|| integer_set(rng));
    let caps = Capabilities {
        revision: 1,
        frequencies: map_set(&frequencies, Hertz),
        sample_rates: map_set(&rates, SamplesPerSecond),
        bandwidths: bandwidths.as_ref().map(|s| map_set(s, Hertz)),
        gain: GainModel {
            stages: stage
                .iter()
                .map(|s| GainStage {
                    name: "lna".into(),
                    scale: GainScale::Decibels(map_set(s, db)),
                })
                .collect(),
            overall: overall.as_ref().map(|s| map_set(s, db)),
            presets: if rng.chance() {
                vec![GainPreset {
                    name: "linearity".into(),
                    max_index: u32::try_from(rng.below(20)).unwrap_or(0),
                }]
            } else {
                Vec::new()
            },
        },
        agc_modes: if rng.chance() {
            vec!["auto".into()]
        } else {
            Vec::new()
        },
        bias_tee: if rng.chance() {
            BiasTeeSupport::Supported {
                readback: false,
                voltage_mv: None,
                max_current_ma: None,
                limitations: Vec::new(),
            }
        } else {
            BiasTeeSupport::Unsupported
        },
        temperature_sensor: rng.chance(),
        formats: vec![StreamFormat {
            format: SampleFormat::Cu8,
            resolution_bits: Some(8),
        }],
        streaming_changes: StreamingChanges {
            frequency: rng.chance(),
            sample_rate: rng.chance(),
            bandwidth: rng.chance(),
            gain: rng.chance(),
            agc: rng.chance(),
            bias_tee: rng.chance(),
        },
        device_settings: Vec::new(),
    };
    Drawn {
        caps,
        frequencies,
        rates,
        bandwidths,
        overall,
        stage,
    }
}

const ITERATIONS: u64 = 2_000;

#[test]
fn random_sets_are_well_formed() {
    let mut rng = Rng(1);
    for _ in 0..ITERATIONS {
        let drawn = draw(&mut rng);
        assert_eq!(check_capabilities(&drawn.caps), Vec::<String>::new());
    }
}

#[test]
fn a_value_is_accepted_if_and_only_if_it_is_inside_the_declared_limits() {
    let mut rng = Rng(2);
    for _ in 0..ITERATIONS {
        let d = draw(&mut rng);
        let caps = &d.caps;
        let v = rng.between(0, 1_100);
        let ok = |c| validate(c, caps, StreamState::Stopped);

        assert_eq!(
            ok(Command::Frequency(Hertz(v))).is_ok(),
            oracle(&d.frequencies, v)
        );
        assert_eq!(
            ok(Command::SampleRate(SamplesPerSecond(v))).is_ok(),
            oracle(&d.rates, v)
        );
        let bandwidth = ok(Command::Bandwidth(Some(Hertz(v))));
        match &d.bandwidths {
            Some(set) => assert_eq!(bandwidth.is_ok(), oracle(set, v)),
            None => assert_eq!(bandwidth.map_err(|e| e.code()), Err("sdr.unsupported")),
        }
        let overall_gain = GainMode::Overall(db(v));
        let overall = ok(Command::Gain(&overall_gain));
        match &d.overall {
            Some(set) => assert_eq!(overall.is_ok(), oracle(set, v)),
            None => assert_eq!(overall.map_err(|e| e.code()), Err("sdr.unsupported")),
        }
        let stage_gain = GainMode::Stages(vec![StageGain {
            stage: "lna".into(),
            level: GainLevel::Decibels(db(v)),
        }]);
        let stage = ok(Command::Gain(&stage_gain));
        match &d.stage {
            Some(set) => assert_eq!(stage.is_ok(), oracle(set, v)),
            None => assert_eq!(stage.map_err(|e| e.code()), Err("sdr.unsupported")),
        }
        let index = u32::try_from(rng.below(25)).unwrap_or(0);
        let preset_gain = GainMode::Preset {
            name: "linearity".into(),
            index,
        };
        let preset = ok(Command::Gain(&preset_gain));
        match caps.gain.presets.first() {
            Some(p) => assert_eq!(preset.is_ok(), index <= p.max_index),
            None => assert_eq!(preset.map_err(|e| e.code()), Err("sdr.unsupported")),
        }
        let auto = AgcSetting::Mode("auto".into());
        assert_eq!(ok(Command::Agc(&auto)).is_ok(), !caps.agc_modes.is_empty());
        assert!(ok(Command::Agc(&AgcSetting::Off)).is_ok());
        for enabled in [true, false] {
            assert_eq!(ok(Command::BiasTee(enabled)).is_ok(), caps.has_bias_tee());
        }
    }
}

#[test]
fn configure_is_accepted_if_and_only_if_every_value_is() {
    let mut rng = Rng(3);
    for _ in 0..ITERATIONS {
        let d = draw(&mut rng);
        let caps = &d.caps;
        let frequency = rng.between(0, 1_100);
        let rate = rng.between(0, 1_100);
        let bandwidth = rng.chance().then(|| rng.between(0, 1_100));
        let level = rng.between(0, 1_100);
        let bias_tee = rng.chance();
        let agc = rng.chance();
        let gain = match &d.overall {
            Some(_) => GainMode::Overall(db(level)),
            None => GainMode::Stages(Vec::new()),
        };
        let settings = DeviceSettings {
            frequency: Hertz(frequency),
            sample_rate: SamplesPerSecond(rate),
            bandwidth: bandwidth.map(Hertz),
            gain,
            agc: if agc {
                AgcSetting::Mode("auto".into())
            } else {
                AgcSetting::Off
            },
            bias_tee,
            format: SampleFormat::Cu8,
            device_settings: Vec::new(),
        };
        let expected = oracle(&d.frequencies, frequency)
            && oracle(&d.rates, rate)
            && bandwidth.is_none_or(|bandwidth| {
                d.bandwidths.as_ref().is_some_and(|s| oracle(s, bandwidth))
            })
            && d.overall.as_ref().is_none_or(|s| oracle(s, level))
            && (!agc || !caps.agc_modes.is_empty())
            && (!bias_tee || caps.has_bias_tee());
        let result = validate(Command::Configure(&settings), caps, StreamState::Stopped);
        assert_eq!(
            result.is_ok(),
            expected,
            "{settings:?} against {caps:?}: {result:?}"
        );
        // Configure is never accepted while streaming.
        let streaming = validate(Command::Configure(&settings), caps, StreamState::Streaming);
        assert!(streaming.is_err());
        if expected {
            assert_eq!(streaming.map_err(|e| e.code()), Err("sdr.invalid_state"));
        }
    }
}

#[test]
fn while_streaming_only_the_declared_changes_are_accepted() {
    let mut rng = Rng(4);
    for _ in 0..ITERATIONS {
        let d = draw(&mut rng);
        let caps = &d.caps;
        let Some(f) = caps.frequencies.min() else {
            continue;
        };
        let result = validate(Command::Frequency(f), caps, StreamState::Streaming);
        if caps.streaming_changes.frequency {
            assert!(result.is_ok());
        } else {
            assert_eq!(result.map_err(|e| e.code()), Err("sdr.invalid_state"));
        }
        // A value outside the limits is out of range whatever the stream state.
        if let Some(max) = caps.frequencies.max() {
            let above = Hertz(max.0 + 1);
            if !caps.frequencies.contains(above) {
                let result = validate(Command::Frequency(above), caps, StreamState::Streaming);
                assert_eq!(result.map_err(|e| e.code()), Err("sdr.out_of_range"));
            }
        }
    }
}

#[test]
fn out_of_range_errors_carry_the_accepted_values() {
    let mut rng = Rng(5);
    let d = draw(&mut rng);
    let above = Hertz(d.caps.frequencies.max().map_or(0, |m| m.0) + 1);
    match validate(Command::Frequency(above), &d.caps, StreamState::Stopped) {
        Err(SdrHalError::OutOfRange {
            operation,
            setting,
            accepted: AcceptedValues::Hertz(set),
        }) => {
            assert_eq!(operation, Operation::SetFrequency);
            assert_eq!(setting, "frequency");
            assert_eq!(set, d.caps.frequencies);
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn discrete_values_are_never_rounded() {
    let caps = Capabilities {
        sample_rates: ValueSet::List(vec![
            SamplesPerSecond(1_000_000),
            SamplesPerSecond(2_000_000),
        ]),
        ..minimal()
    };
    let error = validate(
        Command::SampleRate(SamplesPerSecond(1_000_001)),
        &caps,
        StreamState::Stopped,
    );
    assert!(matches!(
        error,
        Err(SdrHalError::OutOfRange {
            accepted: AcceptedValues::SamplesPerSecond(_),
            ..
        })
    ));
}

#[test]
fn unknown_agc_modes_and_settings_are_out_of_range_with_the_declared_names() {
    let caps = Capabilities {
        agc_modes: vec!["fast".into(), "slow".into()],
        device_settings: vec![SettingDescriptor {
            key: "ppm".into(),
            label: "Correction".into(),
            kind: SettingKind::Integer {
                min: -10,
                max: 10,
                step: 1,
            },
            default: SettingValue::Integer(0),
        }],
        ..minimal()
    };
    let medium = AgcSetting::Mode("medium".into());
    assert_eq!(
        validate(Command::Agc(&medium), &caps, StreamState::Stopped),
        Err(SdrHalError::OutOfRange {
            operation: Operation::SetAgc,
            setting: "agc".into(),
            accepted: AcceptedValues::Names(vec!["fast".into(), "slow".into()]),
        })
    );
    let unknown = [DeviceSetting {
        key: "gain_mode".into(),
        value: SettingValue::Bool(true),
    }];
    assert_eq!(
        check_device_settings(&caps, Operation::Configure, &unknown),
        Err(SdrHalError::OutOfRange {
            operation: Operation::Configure,
            setting: "gain_mode".into(),
            accepted: AcceptedValues::Names(vec!["ppm".into()]),
        })
    );
    let none = Capabilities {
        device_settings: Vec::new(),
        ..caps
    };
    assert_eq!(
        check_device_settings(&none, Operation::Configure, &unknown).map_err(|e| e.code()),
        Err("sdr.unsupported")
    );
}

fn minimal() -> Capabilities {
    Capabilities {
        revision: 1,
        frequencies: ValueSet::Ranges(vec![ValueRange::continuous(Hertz(10), Hertz(20))]),
        sample_rates: ValueSet::List(vec![SamplesPerSecond(1_000_000)]),
        bandwidths: None,
        gain: GainModel::default(),
        agc_modes: Vec::new(),
        bias_tee: BiasTeeSupport::Unsupported,
        temperature_sensor: false,
        formats: vec![StreamFormat {
            format: SampleFormat::Cu8,
            resolution_bits: Some(8),
        }],
        streaming_changes: StreamingChanges::default(),
        device_settings: Vec::new(),
    }
}

#[test]
fn malformed_capability_sets_are_reported() {
    assert_eq!(check_capabilities(&minimal()), Vec::<String>::new());
    let broken: Vec<(&str, Capabilities)> = vec![
        (
            "revision",
            Capabilities {
                revision: 0,
                ..minimal()
            },
        ),
        (
            "frequencies",
            Capabilities {
                frequencies: ValueSet::Ranges(vec![ValueRange::continuous(Hertz(20), Hertz(10))]),
                ..minimal()
            },
        ),
        (
            "sample rates",
            Capabilities {
                sample_rates: ValueSet::List(Vec::new()),
                ..minimal()
            },
        ),
        (
            "bandwidths",
            Capabilities {
                bandwidths: Some(ValueSet::Ranges(Vec::new())),
                ..minimal()
            },
        ),
        (
            "formats",
            Capabilities {
                formats: Vec::new(),
                ..minimal()
            },
        ),
        (
            "gain stages",
            Capabilities {
                gain: GainModel {
                    stages: vec![
                        GainStage {
                            name: "lna".into(),
                            scale: GainScale::Index { max: 3 },
                        },
                        GainStage {
                            name: "lna".into(),
                            scale: GainScale::Index { max: 3 },
                        },
                    ],
                    ..GainModel::default()
                },
                ..minimal()
            },
        ),
        (
            "overall gain",
            Capabilities {
                gain: GainModel {
                    overall: Some(ValueSet::Ranges(vec![ValueRange::continuous(
                        Decibels(10.0),
                        Decibels(f32::NAN),
                    )])),
                    ..GainModel::default()
                },
                ..minimal()
            },
        ),
        (
            "AGC modes",
            Capabilities {
                agc_modes: vec![String::new()],
                ..minimal()
            },
        ),
        (
            "device setting",
            Capabilities {
                device_settings: vec![SettingDescriptor {
                    key: "ppm".into(),
                    label: "Correction".into(),
                    kind: SettingKind::Integer {
                        min: 5,
                        max: -5,
                        step: 1,
                    },
                    default: SettingValue::Integer(0),
                }],
                ..minimal()
            },
        ),
    ];
    for (what, caps) in broken {
        let problems = check_capabilities(&caps);
        assert!(
            problems.iter().any(|p| p.starts_with(what)),
            "{what} not reported: {problems:?}"
        );
    }
}

/// A device that counts the commands reaching it and reports values it should not have.
struct Spy {
    descriptor: DeviceDescriptor,
    caps: Capabilities,
    calls: Arc<AtomicUsize>,
    streaming: bool,
    disconnected: Arc<AtomicUsize>,
}

impl Spy {
    fn new(caps: Capabilities) -> (Self, Arc<AtomicUsize>, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        let disconnected = Arc::new(AtomicUsize::new(0));
        let spy = Self {
            descriptor: DeviceDescriptor {
                driver: DriverId::Simulated,
                manufacturer: "Spy (simulated)".into(),
                model: "Spy".into(),
                serial: None,
                path: "spy:0".into(),
                simulated: true,
            },
            caps,
            calls: Arc::clone(&calls),
            streaming: false,
            disconnected: Arc::clone(&disconnected),
        };
        (spy, calls, disconnected)
    }

    #[allow(clippy::unnecessary_wraps)] // the setters of the contract return results
    fn hit<T>(&self, value: T) -> Result<T, SdrHalError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(value)
    }
}

impl Device for Spy {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }
    fn disconnect(&mut self) -> Result<(), SdrHalError> {
        self.disconnected.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn configure(&mut self, settings: &DeviceSettings) -> Result<DeviceSettings, SdrHalError> {
        self.hit(settings.clone())
    }
    fn set_frequency(&mut self, frequency: Hertz) -> Result<Hertz, SdrHalError> {
        self.hit(frequency)
    }
    fn set_sample_rate(&mut self, rate: SamplesPerSecond) -> Result<SamplesPerSecond, SdrHalError> {
        self.hit(rate)
    }
    fn set_bandwidth(&mut self, bandwidth: Option<Hertz>) -> Result<Option<Hertz>, SdrHalError> {
        self.hit(bandwidth)
    }
    fn set_gain(&mut self, gain: &GainMode) -> Result<GainMode, SdrHalError> {
        self.hit(gain.clone())
    }
    fn set_agc(&mut self, agc: &AgcSetting) -> Result<AgcSetting, SdrHalError> {
        self.hit(agc.clone())
    }
    fn set_bias_tee(&mut self, enabled: bool) -> Result<bool, SdrHalError> {
        self.hit(enabled)
    }
    fn start_stream(&mut self) -> Result<Box<dyn StreamReader>, SdrHalError> {
        Err(SdrHalError::DriverUnavailable)
    }
    fn stop_stream(&mut self) -> Result<(), SdrHalError> {
        Ok(())
    }
    fn capabilities(&self) -> &Capabilities {
        &self.caps
    }
    fn status(&self) -> DeviceStatus {
        // Deliberately reports a temperature and a Bias-T state the unit cannot have.
        DeviceStatus {
            read_only: false,
            connection: ConnectionState::Connected,
            stream: if self.streaming {
                StreamState::Streaming
            } else {
                StreamState::Stopped
            },
            applied: None,
            capabilities_revision: self.caps.revision,
            sample_loss: vec![LossCounter::NOT_OBSERVABLE],
            temperature: Some(TemperatureReading {
                value: Celsius(40.0),
                read_at: std::time::Instant::now(),
            }),
            bias_tee: Some(crate::contract::BiasTeeState {
                enabled: false,
                origin: crate::contract::BiasTeeOrigin::LastCommanded,
            }),
            last_error: None,
        }
    }
}

#[test]
fn refused_commands_never_reach_the_driver() {
    let (spy, calls, _) = Spy::new(minimal());
    let Ok(mut device) = ValidatedDevice::wrap(Box::new(spy)) else {
        panic!("a well-formed set is accepted");
    };
    assert_eq!(
        device.set_frequency(Hertz(30)).map_err(|e| e.code()),
        Err("sdr.out_of_range")
    );
    assert_eq!(
        device.set_bias_tee(false).map_err(|e| e.code()),
        Err("sdr.unsupported")
    );
    assert_eq!(
        device
            .set_agc(&AgcSetting::Mode("auto".into()))
            .map_err(|e| e.code()),
        Err("sdr.unsupported")
    );
    assert_eq!(
        device.set_bandwidth(None).map_err(|e| e.code()),
        Err("sdr.unsupported")
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(device.set_frequency(Hertz(15)), Ok(Hertz(15)));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn the_status_never_shows_what_the_unit_cannot_have() {
    let (spy, _, _) = Spy::new(minimal());
    let Ok(device) = ValidatedDevice::wrap(Box::new(spy)) else {
        panic!("a well-formed set is accepted");
    };
    let status = device.status();
    assert_eq!(status.temperature, None);
    assert_eq!(status.bias_tee, None);
}

#[test]
fn changes_not_declared_are_refused_while_the_driver_streams() {
    let (mut spy, calls, _) = Spy::new(Capabilities {
        streaming_changes: StreamingChanges {
            frequency: true,
            ..StreamingChanges::default()
        },
        sample_rates: ValueSet::List(vec![SamplesPerSecond(1_000_000)]),
        ..minimal()
    });
    spy.streaming = true;
    let Ok(mut device) = ValidatedDevice::wrap(Box::new(spy)) else {
        panic!("a well-formed set is accepted");
    };
    assert!(device.set_frequency(Hertz(12)).is_ok());
    assert_eq!(
        device
            .set_sample_rate(SamplesPerSecond(1_000_000))
            .map_err(|e| e.code()),
        Err("sdr.invalid_state")
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn a_malformed_set_fails_connect_and_closes_the_unit() {
    let (spy, _, disconnected) = Spy::new(Capabilities {
        formats: Vec::new(),
        ..minimal()
    });
    match ValidatedDevice::wrap(Box::new(spy)) {
        Err(SdrHalError::LibraryError {
            operation,
            code,
            context,
        }) => {
            assert_eq!(operation, Operation::Connect);
            assert_eq!(code, MALFORMED_CAPABILITIES_CODE);
            assert!(context.contains("formats"), "{context}");
        }
        Err(other) => panic!("unexpected {other:?}"),
        Ok(_) => panic!("a malformed set was accepted"),
    }
    assert_eq!(disconnected.load(Ordering::SeqCst), 1);
}
