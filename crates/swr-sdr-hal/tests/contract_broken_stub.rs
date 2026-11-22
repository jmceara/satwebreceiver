// SPDX-License-Identifier: GPL-3.0-or-later

//! A deliberately broken driver must fail the contract suite: proof that the suite detects
//! violations. Each defect of the stub is a contract rule broken on purpose, and the test asserts
//! that the suite reports the matching check.

#![allow(clippy::unwrap_used)]

use std::time::Duration;

use swr_sdr_hal::contract::{
    AgcSetting, BiasTeeSupport, Capabilities, ConnectionState, Decibels, Device, DeviceDescriptor,
    DeviceSettings, DeviceStatus, DriverEntryPoint, GainMode, GainModel, GainScale, GainStage,
    Hertz, LossCounter, ReadInfo, SampleBuffer, SampleFormat, SamplesPerSecond, StreamError,
    StreamFormat, StreamReader, StreamState, StreamingChanges, ValueRange, ValueSet,
};
use swr_sdr_hal::testing::{ContractTarget, run_contract_suite};
use swr_sdr_hal::{DriverId, SdrHalError};

fn descriptor() -> DeviceDescriptor {
    DeviceDescriptor {
        driver: DriverId::Simulated,
        manufacturer: "Broken stub (simulated)".into(),
        model: "Broken stub".into(),
        serial: None,
        path: "broken:0".into(),
        simulated: true,
    }
}

fn capabilities() -> Capabilities {
    Capabilities {
        revision: 1,
        frequencies: ValueSet::Ranges(vec![ValueRange::continuous(
            Hertz(24_000_000),
            Hertz(1_700_000_000),
        )]),
        sample_rates: ValueSet::List(vec![SamplesPerSecond(1_000_000)]),
        bandwidths: None,
        gain: GainModel {
            stages: vec![GainStage {
                name: "tuner".into(),
                scale: GainScale::Decibels(ValueSet::List(vec![Decibels(0.0), Decibels(10.0)])),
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
        streaming_changes: StreamingChanges::default(),
        device_settings: Vec::new(),
    }
}

struct BrokenDevice {
    descriptor: DeviceDescriptor,
    capabilities: Capabilities,
    applied: Option<DeviceSettings>,
    closed: bool,
    streaming: bool,
}

impl Device for BrokenDevice {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn disconnect(&mut self) -> Result<(), SdrHalError> {
        self.closed = true;
        Ok(())
    }

    // Defect: applies the frequency before validating the rest (not all-or-nothing).
    fn configure(&mut self, settings: &DeviceSettings) -> Result<DeviceSettings, SdrHalError> {
        let mut applied = self.applied.clone().unwrap_or_else(|| settings.clone());
        applied.frequency = settings.frequency;
        self.applied = Some(applied);
        if !self
            .capabilities
            .sample_rates
            .contains(settings.sample_rate)
        {
            return Err(SdrHalError::DeviceNotFound);
        }
        self.applied = Some(settings.clone());
        Ok(settings.clone())
    }

    fn set_frequency(&mut self, frequency: Hertz) -> Result<Hertz, SdrHalError> {
        if let Some(a) = &mut self.applied {
            a.frequency = frequency;
        }
        Ok(frequency)
    }

    fn set_sample_rate(&mut self, rate: SamplesPerSecond) -> Result<SamplesPerSecond, SdrHalError> {
        if let Some(a) = &mut self.applied {
            a.sample_rate = rate;
        }
        Ok(rate)
    }

    fn set_bandwidth(&mut self, _: Option<Hertz>) -> Result<Option<Hertz>, SdrHalError> {
        Err(SdrHalError::Unsupported {
            operation: swr_sdr_hal::contract::Operation::SetBandwidth,
            feature: "bandwidth",
        })
    }

    fn set_gain(&mut self, gain: &GainMode) -> Result<GainMode, SdrHalError> {
        if let Some(a) = &mut self.applied {
            a.gain = gain.clone();
        }
        Ok(gain.clone())
    }

    fn set_agc(&mut self, agc: &AgcSetting) -> Result<AgcSetting, SdrHalError> {
        Ok(agc.clone())
    }

    // Defect: reports success for a Bias-T it declares unsupported.
    fn set_bias_tee(&mut self, enabled: bool) -> Result<bool, SdrHalError> {
        Ok(enabled)
    }

    fn start_stream(&mut self) -> Result<Box<dyn StreamReader>, SdrHalError> {
        self.streaming = true;
        Ok(Box::new(BrokenReader))
    }

    fn stop_stream(&mut self) -> Result<(), SdrHalError> {
        self.streaming = false;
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
            stream: if self.streaming {
                StreamState::Streaming
            } else {
                StreamState::Stopped
            },
            applied: self.applied.clone(),
            capabilities_revision: self.capabilities.revision,
            sample_loss: vec![LossCounter::NOT_OBSERVABLE],
            temperature: None,
            bias_tee: None,
            last_error: None,
        }
    }
}

/// Defects: the sequence never advances and the reader ignores stop.
struct BrokenReader;

impl StreamReader for BrokenReader {
    fn format(&self) -> SampleFormat {
        SampleFormat::Cu8
    }

    fn read(&mut self, buffer: SampleBuffer<'_>, _: Duration) -> Result<ReadInfo, StreamError> {
        if buffer.format() != SampleFormat::Cu8 {
            return Err(StreamError::FormatMismatch {
                expected: SampleFormat::Cu8,
                found: buffer.format(),
            });
        }
        if buffer.is_empty() {
            return Err(StreamError::EmptyBuffer);
        }
        Ok(ReadInfo {
            samples: buffer.len(),
            sequence: 0,
            discontinuity: false,
            samples_lost: None,
            received_at: None,
        })
    }
}

#[allow(clippy::unnecessary_wraps)] // the signature is the contract's `DiscoverFn`
fn discover() -> Result<Vec<DeviceDescriptor>, SdrHalError> {
    Ok(vec![descriptor()])
}

// Defect: no exclusive open; every connect succeeds.
#[allow(clippy::unnecessary_wraps)] // the signature is the contract's `ConnectFn`
fn connect(_: &DeviceDescriptor) -> Result<Box<dyn Device>, SdrHalError> {
    Ok(Box::new(BrokenDevice {
        descriptor: descriptor(),
        capabilities: capabilities(),
        applied: None,
        closed: false,
        streaming: false,
    }))
}

#[test]
fn the_broken_stub_fails_the_suite() {
    let entry = DriverEntryPoint::new(discover, connect);
    let target = ContractTarget::new("broken stub", entry, &descriptor());
    let report = run_contract_suite(&target);
    assert!(!report.passed(), "{report}");
    for check in [
        "exclusive_open",
        "unconfigured",
        "configure_atomic",
        "unsupported_feature",
        "sequence",
        "stop_stream",
        "streaming_changes",
        "disconnect",
    ] {
        assert!(report.violated(check), "{check} not detected:\n{report}");
    }
    // The report names the target and lists every violation.
    let text = report.to_string();
    assert!(text.contains("broken stub") && text.contains("[exclusive_open]"));
}

#[test]
fn the_validation_of_the_hal_removes_the_capability_defects() {
    // The same broken driver behind the validation the registry applies: the commands its
    // capabilities do not allow no longer reach it, so the defects of validation disappear while
    // the others (exclusive open, sequence, stop) are still reported.
    let entry = DriverEntryPoint::new(discover, connect).validated();
    let target = ContractTarget::new("broken stub, validated", entry, &descriptor());
    let report = run_contract_suite(&target);
    for check in ["configure_atomic", "unsupported_feature", "rejection"] {
        assert!(!report.violated(check), "{check} still violated:\n{report}");
    }
    for check in ["exclusive_open", "sequence", "stop_stream"] {
        assert!(report.violated(check), "{check} not detected:\n{report}");
    }
}
