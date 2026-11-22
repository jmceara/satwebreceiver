// SPDX-License-Identifier: GPL-3.0-or-later

//! A minimal stub implementing the whole device contract from outside the crate: proves that the
//! contract is implementable and object-safe, and exercises the semantics every driver follows
//! (applied values, whole-set validation, a single reader, stop and drop, status origins).
//! The contract suite of every driver is task 046.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use swr_sdr_hal::contract::{
    AgcSetting, BiasTeeOrigin, BiasTeeState, BiasTeeSupport, Capabilities, ConnectionState, Cs16,
    Cu8, Decibels, Device, DeviceDescriptor, DeviceSettings, DeviceStatus, DriverEntryPoint,
    GainLevel, GainMode, GainModel, GainScale, GainStage, Hertz, LossCounter, LossOrigin,
    Operation, ReadInfo, SampleBuffer, SampleFormat, SamplesPerSecond, SettingDescriptor,
    SettingKind, SettingValue, StageGain, StreamError, StreamFormat, StreamReader, StreamState,
    StreamingChanges, ValueRange, ValueSet,
};
use swr_sdr_hal::{AcceptedValues, CONTRACT_VERSION, DriverId, SdrHalError};

const TIMEOUT: Duration = Duration::from_millis(50);

fn capabilities() -> Capabilities {
    Capabilities {
        revision: 1,
        frequencies: ValueSet::Ranges(vec![ValueRange::continuous(
            Hertz(24_000_000),
            Hertz(1_766_000_000),
        )]),
        sample_rates: ValueSet::List(vec![
            SamplesPerSecond(1_024_000),
            SamplesPerSecond(2_048_000),
        ]),
        bandwidths: None,
        gain: GainModel {
            stages: vec![GainStage {
                name: "tuner".into(),
                scale: GainScale::Decibels(ValueSet::Ranges(vec![ValueRange::stepped(
                    Decibels(0.0),
                    Decibels(49.6),
                    Decibels(0.1),
                )])),
            }],
            overall: None,
            presets: Vec::new(),
        },
        agc_modes: vec!["rtl".into()],
        bias_tee: BiasTeeSupport::Supported {
            readback: false,
            voltage_mv: Some(4_500),
            max_current_ma: Some(180),
            limitations: Vec::new(),
        },
        temperature_sensor: false,
        formats: vec![StreamFormat {
            format: SampleFormat::Cu8,
            resolution_bits: Some(8),
        }],
        streaming_changes: StreamingChanges {
            frequency: true,
            gain: true,
            agc: true,
            ..StreamingChanges::default()
        },
        device_settings: vec![SettingDescriptor {
            key: "ppm".into(),
            label: "Frequency correction".into(),
            kind: SettingKind::Integer {
                min: -200,
                max: 200,
                step: 1,
            },
            default: SettingValue::Integer(0),
        }],
    }
}

fn descriptor() -> DeviceDescriptor {
    DeviceDescriptor {
        driver: DriverId::Simulated,
        manufacturer: "Stub".into(),
        model: "Contract stub".into(),
        serial: None,
        path: "stub:0".into(),
        simulated: true,
    }
}

struct Shared {
    stop: AtomicBool,
    reads: AtomicU64,
}

struct StubDevice {
    descriptor: DeviceDescriptor,
    capabilities: Capabilities,
    applied: Option<DeviceSettings>,
    bias_tee: bool,
    closed: bool,
    stream: Option<Arc<Shared>>,
    last_error: Option<SdrHalError>,
}

impl StubDevice {
    fn usable(&mut self, operation: Operation) -> Result<(), SdrHalError> {
        if self.closed {
            return Err(self.fail(SdrHalError::InvalidState {
                operation,
                reason: "the device is closed",
            }));
        }
        Ok(())
    }

    fn streaming(&self) -> bool {
        self.stream
            .as_ref()
            .is_some_and(|s| !s.stop.load(Ordering::Acquire))
    }

    fn fail(&mut self, error: SdrHalError) -> SdrHalError {
        self.last_error = Some(error.clone());
        error
    }

    fn check(&self, operation: Operation, settings: &DeviceSettings) -> Result<(), SdrHalError> {
        let caps = &self.capabilities;
        if !caps.frequencies.contains(settings.frequency) {
            return Err(SdrHalError::OutOfRange {
                operation,
                setting: "frequency".into(),
                accepted: AcceptedValues::Hertz(caps.frequencies.clone()),
            });
        }
        if !caps.sample_rates.contains(settings.sample_rate) {
            return Err(SdrHalError::OutOfRange {
                operation,
                setting: "sample_rate".into(),
                accepted: AcceptedValues::SamplesPerSecond(caps.sample_rates.clone()),
            });
        }
        if settings.bandwidth.is_some() {
            return Err(SdrHalError::Unsupported {
                operation,
                feature: "bandwidth",
            });
        }
        if !caps.supports_format(settings.format) {
            return Err(SdrHalError::OutOfRange {
                operation,
                setting: "format".into(),
                accepted: AcceptedValues::Formats(caps.formats.iter().map(|f| f.format).collect()),
            });
        }
        self.check_gain(operation, &settings.gain)?;
        for setting in &settings.device_settings {
            let Some(d) = caps.device_setting(&setting.key) else {
                return Err(SdrHalError::Unsupported {
                    operation,
                    feature: "device_setting",
                });
            };
            if !d.accepts(&setting.value) {
                return Err(SdrHalError::OutOfRange {
                    operation,
                    setting: setting.key.clone(),
                    accepted: AcceptedValues::Setting(d.kind.clone()),
                });
            }
        }
        Ok(())
    }

    fn check_gain(&self, operation: Operation, gain: &GainMode) -> Result<(), SdrHalError> {
        let GainMode::Stages(stages) = gain else {
            return Err(SdrHalError::Unsupported {
                operation,
                feature: "gain_mode",
            });
        };
        for stage in stages {
            let Some(model) = self.capabilities.gain.stage(&stage.stage) else {
                return Err(SdrHalError::OutOfRange {
                    operation,
                    setting: stage.stage.clone(),
                    accepted: AcceptedValues::Names(
                        self.capabilities
                            .gain
                            .stages
                            .iter()
                            .map(|s| s.name.clone())
                            .collect(),
                    ),
                });
            };
            if !model.scale.accepts(stage.level) {
                return Err(SdrHalError::OutOfRange {
                    operation,
                    setting: stage.stage.clone(),
                    accepted: AcceptedValues::GainStage(model.scale.clone()),
                });
            }
        }
        Ok(())
    }

    fn applied_mut(&mut self, operation: Operation) -> Result<&mut DeviceSettings, SdrHalError> {
        self.usable(operation)?;
        if self.applied.is_none() {
            return Err(self.fail(SdrHalError::InvalidState {
                operation,
                reason: "the device is not configured",
            }));
        }
        Ok(self.applied.as_mut().unwrap())
    }
}

impl Drop for StubDevice {
    fn drop(&mut self) {
        let _ = self.disconnect();
    }
}

impl Device for StubDevice {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn disconnect(&mut self) -> Result<(), SdrHalError> {
        let _ = self.stop_stream();
        self.closed = true;
        Ok(())
    }

    fn configure(&mut self, settings: &DeviceSettings) -> Result<DeviceSettings, SdrHalError> {
        self.usable(Operation::Configure)?;
        if self.streaming() {
            return Err(self.fail(SdrHalError::InvalidState {
                operation: Operation::Configure,
                reason: "the stream is running",
            }));
        }
        if let Err(error) = self.check(Operation::Configure, settings) {
            return Err(self.fail(error));
        }
        self.bias_tee = settings.bias_tee;
        self.applied = Some(settings.clone());
        Ok(settings.clone())
    }

    fn set_frequency(&mut self, frequency: Hertz) -> Result<Hertz, SdrHalError> {
        let operation = Operation::SetFrequency;
        if !self.capabilities.frequencies.contains(frequency) {
            let accepted = AcceptedValues::Hertz(self.capabilities.frequencies.clone());
            return Err(self.fail(SdrHalError::OutOfRange {
                operation,
                setting: "frequency".into(),
                accepted,
            }));
        }
        self.applied_mut(operation)?.frequency = frequency;
        Ok(frequency)
    }

    fn set_sample_rate(&mut self, rate: SamplesPerSecond) -> Result<SamplesPerSecond, SdrHalError> {
        let operation = Operation::SetSampleRate;
        if self.streaming() {
            return Err(self.fail(SdrHalError::InvalidState {
                operation,
                reason: "the sample rate cannot change while streaming",
            }));
        }
        if !self.capabilities.sample_rates.contains(rate) {
            let accepted = AcceptedValues::SamplesPerSecond(self.capabilities.sample_rates.clone());
            return Err(self.fail(SdrHalError::OutOfRange {
                operation,
                setting: "sample_rate".into(),
                accepted,
            }));
        }
        self.applied_mut(operation)?.sample_rate = rate;
        Ok(rate)
    }

    fn set_bandwidth(&mut self, _: Option<Hertz>) -> Result<Option<Hertz>, SdrHalError> {
        Err(self.fail(SdrHalError::Unsupported {
            operation: Operation::SetBandwidth,
            feature: "bandwidth",
        }))
    }

    fn set_gain(&mut self, gain: &GainMode) -> Result<GainMode, SdrHalError> {
        if let Err(error) = self.check_gain(Operation::SetGain, gain) {
            return Err(self.fail(error));
        }
        let applied = self.applied_mut(Operation::SetGain)?;
        applied.gain = gain.clone();
        Ok(applied.gain.clone())
    }

    fn set_agc(&mut self, agc: &AgcSetting) -> Result<AgcSetting, SdrHalError> {
        if let AgcSetting::Mode(mode) = agc
            && !self.capabilities.agc_modes.contains(mode)
        {
            return Err(self.fail(SdrHalError::Unsupported {
                operation: Operation::SetAgc,
                feature: "agc",
            }));
        }
        self.applied_mut(Operation::SetAgc)?.agc = agc.clone();
        Ok(agc.clone())
    }

    fn set_bias_tee(&mut self, enabled: bool) -> Result<bool, SdrHalError> {
        if self.streaming() {
            return Err(self.fail(SdrHalError::InvalidState {
                operation: Operation::SetBiasTee,
                reason: "the Bias-T cannot change while streaming",
            }));
        }
        self.applied_mut(Operation::SetBiasTee)?.bias_tee = enabled;
        self.bias_tee = enabled;
        Ok(enabled)
    }

    fn start_stream(&mut self) -> Result<Box<dyn StreamReader>, SdrHalError> {
        let operation = Operation::StartStream;
        self.applied_mut(operation)?;
        if self.streaming() {
            return Err(self.fail(SdrHalError::InvalidState {
                operation,
                reason: "the stream is already running",
            }));
        }
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            reads: AtomicU64::new(0),
        });
        self.stream = Some(Arc::clone(&shared));
        Ok(Box::new(StubReader {
            shared,
            sequence: 0,
        }))
    }

    fn stop_stream(&mut self) -> Result<(), SdrHalError> {
        if let Some(stream) = self.stream.take() {
            stream.stop.store(true, Ordering::Release);
        }
        Ok(())
    }

    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    fn status(&self) -> DeviceStatus {
        DeviceStatus {
            read_only: false,
            connection: if self.closed {
                ConnectionState::Closed
            } else {
                ConnectionState::Connected
            },
            stream: if self.streaming() {
                StreamState::Streaming
            } else {
                StreamState::Stopped
            },
            applied: self.applied.clone(),
            capabilities_revision: self.capabilities.revision,
            sample_loss: vec![LossCounter {
                origin: LossOrigin::DetectedByDriver,
                events: Some(0),
                samples: Some(0),
            }],
            temperature: None,
            bias_tee: Some(BiasTeeState {
                enabled: self.bias_tee,
                origin: BiasTeeOrigin::LastCommanded,
            }),
            last_error: self.last_error.clone(),
        }
    }
}

struct StubReader {
    shared: Arc<Shared>,
    sequence: u64,
}

impl Drop for StubReader {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
    }
}

impl StreamReader for StubReader {
    fn format(&self) -> SampleFormat {
        SampleFormat::Cu8
    }

    fn read(
        &mut self,
        buffer: SampleBuffer<'_>,
        _timeout: Duration,
    ) -> Result<ReadInfo, StreamError> {
        if self.shared.stop.load(Ordering::Acquire) {
            return Err(StreamError::Stopped);
        }
        let SampleBuffer::Cu8(samples) = buffer else {
            return Err(StreamError::FormatMismatch {
                expected: SampleFormat::Cu8,
                found: buffer.format(),
            });
        };
        if samples.is_empty() {
            return Err(StreamError::EmptyBuffer);
        }
        for (n, sample) in samples.iter_mut().enumerate() {
            let v = u8::try_from(n % 256).unwrap();
            *sample = Cu8 { i: v, q: 255 - v };
        }
        let info = ReadInfo {
            samples: samples.len(),
            sequence: self.sequence,
            discontinuity: false,
            samples_lost: None,
            received_at: None,
        };
        self.sequence += 1;
        self.shared.reads.fetch_add(1, Ordering::Relaxed);
        Ok(info)
    }
}

#[allow(clippy::unnecessary_wraps)] // the signature is the contract's `DiscoverFn`
fn discover() -> Result<Vec<DeviceDescriptor>, SdrHalError> {
    Ok(vec![descriptor()])
}

fn connect(d: &DeviceDescriptor) -> Result<Box<dyn Device>, SdrHalError> {
    if d.path != "stub:0" {
        return Err(SdrHalError::DeviceNotFound);
    }
    Ok(Box::new(StubDevice {
        descriptor: d.clone(),
        capabilities: capabilities(),
        applied: None,
        bias_tee: false,
        closed: false,
        stream: None,
        last_error: None,
    }))
}

const ENTRY: DriverEntryPoint = DriverEntryPoint::new(discover, connect);

fn settings() -> DeviceSettings {
    DeviceSettings {
        frequency: Hertz(137_100_000),
        sample_rate: SamplesPerSecond(1_024_000),
        bandwidth: None,
        gain: GainMode::Stages(vec![StageGain {
            stage: "tuner".into(),
            level: GainLevel::Decibels(Decibels(37.2)),
        }]),
        agc: AgcSetting::Off,
        bias_tee: false,
        format: SampleFormat::Cu8,
        device_settings: Vec::new(),
    }
}

fn open() -> Box<dyn Device> {
    let found = ENTRY.discover().unwrap();
    assert_eq!(found.len(), 1);
    ENTRY.connect(&found[0]).unwrap()
}

#[test]
fn the_contract_has_a_version() {
    assert_eq!(CONTRACT_VERSION, "1.3");
}

#[test]
fn discovery_and_connect_go_through_the_entry_point() {
    let device = open();
    assert!(device.descriptor().simulated);
    let mut missing = descriptor();
    missing.path = "stub:9".into();
    assert_eq!(
        ENTRY.connect(&missing).err(),
        Some(SdrHalError::DeviceNotFound)
    );
}

#[test]
fn configure_validates_the_whole_set_before_applying() {
    let mut device = open();
    let mut bad = settings();
    bad.frequency = Hertz(2_000_000_000);
    let error = device.configure(&bad).unwrap_err();
    assert_eq!(error.code(), "sdr.out_of_range");
    assert_eq!(device.status().applied, None);
    assert_eq!(device.status().last_error, Some(error));

    let mut bad_setting = settings();
    bad_setting
        .device_settings
        .push(swr_sdr_hal::contract::DeviceSetting {
            key: "ppm".into(),
            value: SettingValue::Integer(500),
        });
    assert_eq!(
        device.configure(&bad_setting).unwrap_err().code(),
        "sdr.out_of_range"
    );
    assert_eq!(device.status().applied, None);

    assert_eq!(device.configure(&settings()).unwrap(), settings());
    assert_eq!(device.status().applied, Some(settings()));
}

#[test]
fn setters_return_the_applied_value_and_refuse_what_is_absent() {
    let mut device = open();
    device.configure(&settings()).unwrap();
    assert_eq!(
        device.set_frequency(Hertz(137_912_500)).unwrap(),
        Hertz(137_912_500)
    );
    assert_eq!(
        device.set_sample_rate(SamplesPerSecond(2_048_000)).unwrap(),
        SamplesPerSecond(2_048_000)
    );
    assert_eq!(
        device
            .set_sample_rate(SamplesPerSecond(3_000_000))
            .unwrap_err()
            .code(),
        "sdr.out_of_range"
    );
    assert_eq!(
        device
            .set_bandwidth(Some(Hertz(1_000_000)))
            .unwrap_err()
            .code(),
        "sdr.unsupported"
    );
    let stage = GainMode::Stages(vec![StageGain {
        stage: "tuner".into(),
        level: GainLevel::Decibels(Decibels(20.7)),
    }]);
    assert_eq!(device.set_gain(&stage).unwrap(), stage);
    assert_eq!(
        device
            .set_gain(&GainMode::Overall(Decibels(10.0)))
            .unwrap_err()
            .code(),
        "sdr.unsupported"
    );
    assert_eq!(
        device.set_agc(&AgcSetting::Mode("rtl".into())).unwrap(),
        AgcSetting::Mode("rtl".into())
    );
    assert!(device.set_bias_tee(true).unwrap());
    assert_eq!(
        device.status().bias_tee,
        Some(BiasTeeState {
            enabled: true,
            origin: BiasTeeOrigin::LastCommanded
        })
    );
    assert!(device.capabilities().has_bias_tee());
    assert_eq!(device.status().capabilities_revision, 1);
}

#[test]
fn the_reader_runs_on_another_thread_while_control_continues() {
    let mut device = open();
    assert_eq!(
        device.start_stream().err().map(|e| e.code()),
        Some("sdr.invalid_state")
    );
    device.configure(&settings()).unwrap();
    let mut reader = device.start_stream().unwrap();
    assert_eq!(reader.format(), SampleFormat::Cu8);
    assert_eq!(
        device.start_stream().err().map(|e| e.code()),
        Some("sdr.invalid_state")
    );
    assert_eq!(device.status().stream, StreamState::Streaming);

    let acquisition = thread::spawn(move || {
        let mut block = vec![Cu8::default(); 256];
        let mut sequences = Vec::new();
        loop {
            match reader.read(SampleBuffer::from(&mut block[..]), TIMEOUT) {
                Ok(info) => {
                    assert_eq!(info.samples, 256);
                    sequences.push(info.sequence);
                }
                Err(StreamError::Timeout) => {}
                Err(error) => return (error, sequences),
            }
            thread::yield_now();
        }
    });
    // Control operations allowed while streaming keep working.
    for _ in 0..10 {
        device.set_frequency(Hertz(137_100_000)).unwrap();
    }
    assert_eq!(
        device.set_bias_tee(true).unwrap_err().code(),
        "sdr.invalid_state"
    );
    thread::sleep(Duration::from_millis(5));
    device.stop_stream().unwrap();
    let (end, sequences) = acquisition.join().unwrap();
    assert_eq!(end, StreamError::Stopped);
    assert!(sequences.iter().enumerate().all(|(n, &s)| s == n as u64));
    assert_eq!(device.status().stream, StreamState::Stopped);
    device.stop_stream().unwrap();
}

#[test]
fn reader_errors_do_not_consume_the_stream() {
    let mut device = open();
    device.configure(&settings()).unwrap();
    let mut reader = device.start_stream().unwrap();
    let mut wrong = [Cs16::default(); 4];
    assert_eq!(
        reader.read(SampleBuffer::from(&mut wrong[..]), TIMEOUT),
        Err(StreamError::FormatMismatch {
            expected: SampleFormat::Cu8,
            found: SampleFormat::Cs16
        })
    );
    let mut empty: [Cu8; 0] = [];
    assert_eq!(
        reader.read(SampleBuffer::from(&mut empty[..]), TIMEOUT),
        Err(StreamError::EmptyBuffer)
    );
    let mut block = [Cu8::default(); 3];
    let info = reader
        .read(SampleBuffer::from(&mut block[..]), TIMEOUT)
        .unwrap();
    assert_eq!(info.sequence, 0);
    assert_eq!(block[1], Cu8 { i: 1, q: 254 });
}

#[test]
fn dropping_the_reader_or_the_device_stops_the_stream() {
    let mut device = open();
    device.configure(&settings()).unwrap();
    drop(device.start_stream().unwrap());
    assert_eq!(device.status().stream, StreamState::Stopped);
    let mut reader = device.start_stream().unwrap();
    drop(device);
    let mut block = [Cu8::default(); 3];
    assert_eq!(
        reader.read(SampleBuffer::from(&mut block[..]), TIMEOUT),
        Err(StreamError::Stopped)
    );
}

#[test]
fn disconnect_is_idempotent_and_closes_the_device() {
    let mut device = open();
    device.configure(&settings()).unwrap();
    device.disconnect().unwrap();
    device.disconnect().unwrap();
    assert_eq!(device.status().connection, ConnectionState::Closed);
    assert_eq!(
        device.set_frequency(Hertz(137_100_000)).unwrap_err().code(),
        "sdr.invalid_state"
    );
    assert_eq!(
        device.status().sample_loss[0].origin,
        LossOrigin::DetectedByDriver
    );
}

#[test]
fn devices_and_readers_cross_threads() {
    fn assert_send<T: Send + ?Sized>() {}
    assert_send::<dyn Device>();
    assert_send::<dyn StreamReader>();
    assert_send::<Box<dyn Device>>();
}
