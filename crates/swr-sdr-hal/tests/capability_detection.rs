// SPDX-License-Identifier: GPL-3.0-or-later

//! Capability detection and the rejection of incompatible commands (task 039), through the
//! devices the registry hands out: the simulated profiles, a stub with a malformed capability set
//! and the negative cases generated for any driver.

#![cfg(feature = "driver-simulated")]
#![allow(clippy::unwrap_used)]

use swr_sdr_hal::contract::{
    AgcSetting, BiasTeeSupport, Capabilities, ConnectionState, Decibels, Device, DeviceDescriptor,
    DeviceSettings, DeviceStatus, DriverEntryPoint, GainLevel, GainMode, GainModel, Hertz,
    LossCounter, MALFORMED_CAPABILITIES_CODE, Operation, SampleFormat, SamplesPerSecond, StageGain,
    StreamFormat, StreamReader, StreamState, StreamingChanges, ValueRange, ValueSet, validate,
};
use swr_sdr_hal::simulated::{self, Pacing, Profile, SimulatedUnit};
use swr_sdr_hal::testing::{CaseCommand, Expected, negative_cases};
use swr_sdr_hal::{AcceptedValues, DriverId, SdrHalError, find};

fn install(id: &str, profile: Profile) -> simulated::InstalledUnit {
    simulated::install(SimulatedUnit {
        pacing: Pacing::Unpaced,
        ..SimulatedUnit::new(id, profile)
    })
    .unwrap()
}

/// Opens through the registry, as the device manager does.
fn open(unit: &simulated::InstalledUnit) -> Box<dyn Device> {
    let entry = find("simulated").unwrap().entry_point().unwrap();
    assert!(entry.is_validated());
    entry.connect(unit.descriptor()).unwrap()
}

fn minimal_settings() -> DeviceSettings {
    DeviceSettings {
        frequency: Hertz(137_100_000),
        sample_rate: SamplesPerSecond(1_000_000),
        bandwidth: None,
        gain: GainMode::Stages(vec![StageGain {
            stage: "tuner".into(),
            level: GainLevel::Decibels(Decibels(20.0)),
        }]),
        agc: AgcSetting::Off,
        bias_tee: false,
        format: SampleFormat::Cu8,
        device_settings: Vec::new(),
    }
}

#[test]
fn the_minimal_profile_reports_agc_bias_tee_and_temperature_as_unsupported() {
    let unit = install("cap-minimal-unsupported", Profile::Minimal);
    let mut device = open(&unit);
    device.configure(&minimal_settings()).unwrap();
    for result in [
        device.set_agc(&AgcSetting::Mode("auto".into())).map(|_| ()),
        device.set_bias_tee(true).map(|_| ()),
        device.set_bias_tee(false).map(|_| ()),
        device.set_bandwidth(Some(Hertz(1_000_000))).map(|_| ()),
    ] {
        assert_eq!(result.map_err(|e| e.code()), Err("sdr.unsupported"));
    }
    let caps = device.capabilities();
    assert!(!caps.temperature_sensor);
    assert_eq!(caps.bias_tee, BiasTeeSupport::Unsupported);
    let status = device.status();
    assert_eq!(status.temperature, None, "temperature is never estimated");
    assert_eq!(status.bias_tee, None);
}

#[test]
fn an_out_of_range_command_lists_what_is_accepted() {
    let unit = install("cap-minimal-out-of-range", Profile::Minimal);
    let mut device = open(&unit);
    device.configure(&minimal_settings()).unwrap();
    match device.set_sample_rate(SamplesPerSecond(1_500_000)) {
        Err(SdrHalError::OutOfRange {
            operation,
            setting,
            accepted: AcceptedValues::SamplesPerSecond(set),
        }) => {
            assert_eq!(operation, Operation::SetSampleRate);
            assert_eq!(setting, "sample_rate");
            assert_eq!(set, device.capabilities().sample_rates);
        }
        other => panic!("unexpected {other:?}"),
    }
    let stage = GainMode::Stages(vec![StageGain {
        stage: "tuner".into(),
        level: GainLevel::Decibels(Decibels(25.0)),
    }]);
    // A discrete gain is never rounded to the nearest listed value.
    assert!(matches!(
        device.set_gain(&stage),
        Err(SdrHalError::OutOfRange {
            accepted: AcceptedValues::GainStage(_),
            ..
        })
    ));
    assert_eq!(device.status().applied.unwrap(), {
        let mut expected = minimal_settings();
        expected.gain = GainMode::Stages(vec![StageGain {
            stage: "tuner".into(),
            level: GainLevel::Decibels(Decibels(20.0)),
        }]);
        expected
    });
}

#[test]
fn configure_is_all_or_nothing() {
    let unit = install("cap-full-atomic", Profile::Full);
    let mut device = open(&unit);
    let base = DeviceSettings {
        frequency: Hertz(137_100_000),
        sample_rate: SamplesPerSecond(2_000_000),
        bandwidth: None,
        gain: GainMode::Overall(Decibels(20.0)),
        agc: AgcSetting::Off,
        bias_tee: false,
        format: SampleFormat::Cf32,
        device_settings: Vec::new(),
    };
    let applied = device.configure(&base).unwrap();
    let bad = DeviceSettings {
        frequency: Hertz(400_000_000),
        gain: GainMode::Overall(Decibels(20.0)),
        sample_rate: SamplesPerSecond(5_000_000),
        bandwidth: Some(Hertz(4_000_000)),
        agc: AgcSetting::Mode("turbo".into()),
        ..base.clone()
    };
    assert_eq!(
        device.configure(&bad).map_err(|e| e.code()),
        Err("sdr.out_of_range")
    );
    assert_eq!(device.status().applied, Some(applied));
    // The same set with a valid AGC is accepted: its bandwidth is validated at the requested
    // sample rate, not at the current one.
    let good = DeviceSettings {
        agc: AgcSetting::Mode("auto".into()),
        ..bad
    };
    let applied = device.configure(&good).unwrap();
    assert_eq!(applied.bandwidth, Some(Hertz(4_000_000)));
}

#[test]
fn a_quantized_value_is_returned_and_shown_in_the_status() {
    let unit = install("cap-full-quantized", Profile::Full);
    let mut device = open(&unit);
    let settings = DeviceSettings {
        frequency: Hertz(137_100_004),
        sample_rate: SamplesPerSecond(1_000_000),
        bandwidth: None,
        gain: GainMode::Overall(Decibels(10.0)),
        agc: AgcSetting::Off,
        bias_tee: false,
        format: SampleFormat::Cf32,
        device_settings: Vec::new(),
    };
    assert_eq!(
        device.configure(&settings).unwrap().frequency,
        Hertz(137_100_000)
    );
    let applied = device.set_frequency(Hertz(137_912_506)).unwrap();
    assert_eq!(applied, Hertz(137_912_510));
    assert_eq!(device.status().applied.unwrap().frequency, applied);
}

#[test]
fn a_rate_change_raises_the_revision_and_the_new_limits_apply() {
    let unit = install("cap-full-revision", Profile::Full);
    let mut device = open(&unit);
    let settings = DeviceSettings {
        frequency: Hertz(137_100_000),
        sample_rate: SamplesPerSecond(2_000_000),
        bandwidth: None,
        gain: GainMode::Overall(Decibels(10.0)),
        agc: AgcSetting::Off,
        bias_tee: false,
        format: SampleFormat::Cf32,
        device_settings: Vec::new(),
    };
    device.configure(&settings).unwrap();
    let before = device.capabilities().revision;
    assert!(device.set_bandwidth(Some(Hertz(1_500_000))).is_ok());
    device.set_sample_rate(SamplesPerSecond(1_000_000)).unwrap();
    let after = device.capabilities().revision;
    assert!(after > before, "revision {before} -> {after}");
    assert_eq!(device.status().capabilities_revision, after);
    assert_eq!(
        device
            .set_bandwidth(Some(Hertz(1_500_000)))
            .map_err(|e| e.code()),
        Err("sdr.out_of_range")
    );
}

#[test]
fn the_full_profile_reads_its_temperature_sensor() {
    let unit = install("cap-full-temperature", Profile::Full);
    let device = open(&unit);
    assert!(device.capabilities().temperature_sensor);
    let first = device.status().temperature.unwrap();
    // Read at most once per interval: an immediate second status reuses the reading.
    assert_eq!(device.status().temperature, Some(first));
}

#[test]
fn every_generated_negative_case_is_refused_by_the_validator() {
    for (id, profile) in [
        ("cap-gen-full", Profile::Full),
        ("cap-gen-minimal", Profile::Minimal),
    ] {
        let unit = install(id, profile);
        let device = open(&unit);
        let caps = device.capabilities().clone();
        let base = DeviceSettings {
            frequency: caps.frequencies.min().unwrap(),
            sample_rate: caps.sample_rates.min().unwrap(),
            bandwidth: None,
            gain: GainMode::Stages(Vec::new()),
            agc: AgcSetting::Off,
            bias_tee: false,
            format: caps.formats[0].format,
            device_settings: Vec::new(),
        };
        let cases = negative_cases(&caps, &base);
        assert!(cases.len() >= 10, "{profile:?}: {} cases", cases.len());
        for case in cases {
            let result = validate(case.command.as_command(), &caps, StreamState::Stopped);
            let code = match case.expected {
                Expected::OutOfRange => "sdr.out_of_range",
                Expected::Unsupported => "sdr.unsupported",
            };
            assert_eq!(result.map_err(|e| e.code()), Err(code), "{}", case.what);
        }
    }
}

#[test]
fn negative_cases_cover_limits_steps_names_and_absent_features() {
    let caps = Capabilities {
        revision: 1,
        frequencies: ValueSet::Ranges(vec![ValueRange::stepped(Hertz(100), Hertz(200), Hertz(10))]),
        sample_rates: ValueSet::List(vec![SamplesPerSecond(1_000), SamplesPerSecond(3_000)]),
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
    };
    let base = DeviceSettings {
        frequency: Hertz(100),
        sample_rate: SamplesPerSecond(1_000),
        bandwidth: None,
        gain: GainMode::Stages(Vec::new()),
        agc: AgcSetting::Off,
        bias_tee: false,
        format: SampleFormat::Cu8,
        device_settings: Vec::new(),
    };
    let cases = negative_cases(&caps, &base);
    let has = |command: CaseCommand| cases.iter().any(|c| c.command == command);
    for f in [99, 201, 101] {
        assert!(has(CaseCommand::Frequency(Hertz(f))), "frequency {f}");
    }
    for r in [999, 3_001, 2_000] {
        assert!(
            has(CaseCommand::SampleRate(SamplesPerSecond(r))),
            "rate {r}"
        );
    }
    assert!(has(CaseCommand::BiasTee(false)));
    assert!(has(CaseCommand::Bandwidth(None)));
    assert!(has(CaseCommand::Agc(AgcSetting::Mode("auto".into()))));
    assert!(cases.iter().all(|c| match &c.command {
        CaseCommand::Configure(s) => s != &base,
        _ => true,
    }));
}

// A stub whose driver reports an empty format list: the registry-style entry point refuses it.

fn stub_descriptor() -> DeviceDescriptor {
    DeviceDescriptor {
        driver: DriverId::Simulated,
        manufacturer: "Malformed stub (simulated)".into(),
        model: "Malformed stub".into(),
        serial: None,
        path: "malformed:0".into(),
        simulated: true,
    }
}

struct Malformed {
    descriptor: DeviceDescriptor,
    caps: Capabilities,
}

impl Device for Malformed {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }
    fn disconnect(&mut self) -> Result<(), SdrHalError> {
        Ok(())
    }
    fn configure(&mut self, s: &DeviceSettings) -> Result<DeviceSettings, SdrHalError> {
        Ok(s.clone())
    }
    fn set_frequency(&mut self, f: Hertz) -> Result<Hertz, SdrHalError> {
        Ok(f)
    }
    fn set_sample_rate(&mut self, r: SamplesPerSecond) -> Result<SamplesPerSecond, SdrHalError> {
        Ok(r)
    }
    fn set_bandwidth(&mut self, b: Option<Hertz>) -> Result<Option<Hertz>, SdrHalError> {
        Ok(b)
    }
    fn set_gain(&mut self, g: &GainMode) -> Result<GainMode, SdrHalError> {
        Ok(g.clone())
    }
    fn set_agc(&mut self, a: &AgcSetting) -> Result<AgcSetting, SdrHalError> {
        Ok(a.clone())
    }
    fn set_bias_tee(&mut self, e: bool) -> Result<bool, SdrHalError> {
        Ok(e)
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
        DeviceStatus {
            read_only: false,
            connection: ConnectionState::Connected,
            stream: StreamState::Stopped,
            applied: None,
            capabilities_revision: 1,
            sample_loss: vec![LossCounter::NOT_OBSERVABLE],
            temperature: None,
            bias_tee: None,
            last_error: None,
        }
    }
}

#[allow(clippy::unnecessary_wraps)] // the signature is the contract's `DiscoverFn`
fn discover() -> Result<Vec<DeviceDescriptor>, SdrHalError> {
    Ok(vec![stub_descriptor()])
}

#[allow(clippy::unnecessary_wraps)] // the signature is the contract's `ConnectFn`
fn connect(_: &DeviceDescriptor) -> Result<Box<dyn Device>, SdrHalError> {
    Ok(Box::new(Malformed {
        descriptor: stub_descriptor(),
        caps: Capabilities {
            revision: 1,
            frequencies: ValueSet::Ranges(vec![ValueRange::continuous(Hertz(10), Hertz(20))]),
            sample_rates: ValueSet::List(vec![SamplesPerSecond(1)]),
            bandwidths: None,
            gain: GainModel::default(),
            agc_modes: Vec::new(),
            bias_tee: BiasTeeSupport::Unsupported,
            temperature_sensor: false,
            formats: Vec::new(),
            streaming_changes: StreamingChanges::default(),
            device_settings: Vec::new(),
        },
    }))
}

#[test]
fn a_malformed_capability_set_fails_connect() {
    let raw = DriverEntryPoint::new(discover, connect);
    assert!(raw.connect(&stub_descriptor()).is_ok());
    match raw.validated().connect(&stub_descriptor()) {
        Err(SdrHalError::LibraryError {
            operation, code, ..
        }) => {
            assert_eq!(operation, Operation::Connect);
            assert_eq!(code, MALFORMED_CAPABILITIES_CODE);
        }
        Err(other) => panic!("unexpected {other:?}"),
        Ok(_) => panic!("a malformed set was accepted"),
    }
}
