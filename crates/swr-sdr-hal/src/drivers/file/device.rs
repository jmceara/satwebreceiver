// SPDX-License-Identifier: GPL-3.0-or-later

//! An IQ file opened as a device: fixed frequency, rate and format from the file; no gain, AGC,
//! bandwidth or Bias-T; two device settings, `pacing` and `loop`.

use std::fs::File;
use std::sync::Arc;

use crate::contract::{
    AgcSetting, BiasTeeSupport, Capabilities, ConnectionState, Device, DeviceDescriptor,
    DeviceSetting, DeviceSettings, DeviceStatus, GainMode, GainModel, Hertz, LossCounter,
    LossOrigin, Operation, SamplesPerSecond, SettingDescriptor, SettingKind, SettingValue,
    StreamFormat, StreamReader, StreamState, StreamingChanges, ValueSet, check_frequency,
    check_rate, validate_settings,
};
use crate::error::SdrHalError;

use super::catalog::Entry;
use super::stream::{FilePacing, FileReader, Playback, StreamControl};

/// Key of the pacing setting (`real_time` or `fast`).
pub const PACING_KEY: &str = "pacing";
/// Key of the loop setting (`true`: start again at the end of the file).
pub const LOOP_KEY: &str = "loop";

pub(crate) fn capabilities(entry: &Entry) -> Capabilities {
    Capabilities {
        revision: 1,
        frequencies: ValueSet::List(vec![Hertz(entry.frequency_hz)]),
        sample_rates: ValueSet::List(vec![SamplesPerSecond(entry.sample_rate)]),
        bandwidths: None,
        gain: GainModel::default(),
        agc_modes: Vec::new(),
        bias_tee: BiasTeeSupport::Unsupported,
        temperature_sensor: false,
        formats: vec![StreamFormat {
            format: entry.format,
            resolution_bits: None,
        }],
        streaming_changes: StreamingChanges::default(),
        device_settings: vec![
            SettingDescriptor {
                key: PACING_KEY.to_owned(),
                label: "Pacing".to_owned(),
                kind: SettingKind::Choice(vec![
                    FilePacing::RealTime.name().to_owned(),
                    FilePacing::Fast.name().to_owned(),
                ]),
                default: SettingValue::Choice(FilePacing::RealTime.name().to_owned()),
            },
            SettingDescriptor {
                key: LOOP_KEY.to_owned(),
                label: "Loop".to_owned(),
                kind: SettingKind::Bool,
                default: SettingValue::Bool(false),
            },
        ],
    }
}

pub(crate) struct FileDevice {
    descriptor: DeviceDescriptor,
    entry: Entry,
    capabilities: Capabilities,
    applied: Option<DeviceSettings>,
    closed: bool,
    stream: Option<Arc<StreamControl>>,
    last_error: Option<SdrHalError>,
}

impl FileDevice {
    pub(crate) fn new(descriptor: DeviceDescriptor, entry: Entry) -> Self {
        let capabilities = capabilities(&entry);
        Self {
            descriptor,
            entry,
            capabilities,
            applied: None,
            closed: false,
            stream: None,
            last_error: None,
        }
    }

    fn record<T>(&mut self, result: Result<T, SdrHalError>) -> Result<T, SdrHalError> {
        if let Err(error) = &result {
            self.last_error = Some(error.clone());
        }
        result
    }

    fn streaming(&self) -> bool {
        self.stream.as_ref().is_some_and(|s| !s.is_stopped())
    }

    fn usable(&self, operation: Operation) -> Result<(), SdrHalError> {
        if self.closed {
            return Err(SdrHalError::InvalidState {
                operation,
                reason: "the device is closed",
            });
        }
        Ok(())
    }

    fn configured(&self, operation: Operation) -> Result<DeviceSettings, SdrHalError> {
        self.applied.clone().ok_or(SdrHalError::InvalidState {
            operation,
            reason: "the device is not configured",
        })
    }

    fn not_streaming(&self, operation: Operation) -> Result<(), SdrHalError> {
        if self.streaming() {
            return Err(SdrHalError::InvalidState {
                operation,
                reason: "the setting cannot change while streaming",
            });
        }
        Ok(())
    }

    fn try_configure(&mut self, settings: &DeviceSettings) -> Result<DeviceSettings, SdrHalError> {
        let operation = Operation::Configure;
        self.usable(operation)?;
        if self.streaming() {
            return Err(SdrHalError::InvalidState {
                operation,
                reason: "the stream is running",
            });
        }
        validate_settings(&self.capabilities, settings)?;
        let device_settings = self
            .capabilities
            .device_settings
            .iter()
            .map(|d| DeviceSetting {
                key: d.key.clone(),
                value: settings
                    .device_settings
                    .iter()
                    .rev()
                    .find(|s| s.key == d.key)
                    .map_or_else(|| d.default.clone(), |s| s.value.clone()),
            })
            .collect();
        let applied = DeviceSettings {
            frequency: settings.frequency,
            sample_rate: settings.sample_rate,
            bandwidth: None,
            gain: GainMode::Stages(Vec::new()),
            agc: AgcSetting::Off,
            bias_tee: false,
            format: settings.format,
            device_settings,
        };
        self.applied = Some(applied.clone());
        Ok(applied)
    }

    fn try_start_stream(&mut self) -> Result<Box<dyn StreamReader>, SdrHalError> {
        let operation = Operation::StartStream;
        self.usable(operation)?;
        let settings = self.configured(operation)?;
        if self.streaming() {
            return Err(SdrHalError::InvalidState {
                operation,
                reason: "the stream is already running",
            });
        }
        let mut pacing = FilePacing::RealTime;
        let mut looping = false;
        for setting in &settings.device_settings {
            match (setting.key.as_str(), &setting.value) {
                (PACING_KEY, SettingValue::Choice(name)) => {
                    pacing = FilePacing::parse(name).unwrap_or(FilePacing::RealTime);
                }
                (LOOP_KEY, SettingValue::Bool(on)) => looping = *on,
                _ => {}
            }
        }
        let file = File::open(&self.entry.data).map_err(|_| SdrHalError::Disconnected)?;
        let bytes = file
            .metadata()
            .map_err(|_| SdrHalError::Disconnected)?
            .len();
        let control = Arc::new(StreamControl::default());
        self.stream = Some(Arc::clone(&control));
        Ok(Box::new(FileReader::new(
            Playback {
                file,
                format: self.entry.format,
                rate: self.entry.sample_rate,
                pacing,
                looping,
                losses: self.entry.losses.clone(),
                control,
            },
            bytes,
        )))
    }

    fn fixed<T>(
        &mut self,
        operation: Operation,
        check: impl FnOnce(&Capabilities) -> Result<(), SdrHalError>,
        value: T,
    ) -> Result<T, SdrHalError> {
        self.usable(operation)?;
        check(&self.capabilities)?;
        self.configured(operation)?;
        self.not_streaming(operation)?;
        Ok(value)
    }
}

impl Drop for FileDevice {
    fn drop(&mut self) {
        let _ = self.disconnect();
    }
}

impl Device for FileDevice {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn disconnect(&mut self) -> Result<(), SdrHalError> {
        if let Some(stream) = self.stream.take() {
            stream.stop();
        }
        if !self.closed {
            self.closed = true;
            super::release(&self.entry.data);
        }
        Ok(())
    }

    fn configure(&mut self, settings: &DeviceSettings) -> Result<DeviceSettings, SdrHalError> {
        let result = self.try_configure(settings);
        self.record(result)
    }

    fn set_frequency(&mut self, frequency: Hertz) -> Result<Hertz, SdrHalError> {
        let result = self.fixed(
            Operation::SetFrequency,
            |caps| check_frequency(caps, Operation::SetFrequency, frequency),
            frequency,
        );
        self.record(result)
    }

    fn set_sample_rate(&mut self, rate: SamplesPerSecond) -> Result<SamplesPerSecond, SdrHalError> {
        let result = self.fixed(
            Operation::SetSampleRate,
            |caps| check_rate(caps, Operation::SetSampleRate, rate),
            rate,
        );
        self.record(result)
    }

    fn set_bandwidth(&mut self, _bandwidth: Option<Hertz>) -> Result<Option<Hertz>, SdrHalError> {
        let result = self
            .usable(Operation::SetBandwidth)
            .and(Err(SdrHalError::Unsupported {
                operation: Operation::SetBandwidth,
                feature: "bandwidth",
            }));
        self.record(result)
    }

    fn set_gain(&mut self, gain: &GainMode) -> Result<GainMode, SdrHalError> {
        let operation = Operation::SetGain;
        let result = self.usable(operation).and_then(|()| match gain {
            GainMode::Stages(stages) if stages.is_empty() => {
                self.configured(operation)?;
                Ok(GainMode::Stages(Vec::new()))
            }
            _ => Err(SdrHalError::Unsupported {
                operation,
                feature: "gain",
            }),
        });
        self.record(result)
    }

    fn set_agc(&mut self, agc: &AgcSetting) -> Result<AgcSetting, SdrHalError> {
        let operation = Operation::SetAgc;
        let result = self.usable(operation).and_then(|()| match agc {
            AgcSetting::Off => {
                self.configured(operation)?;
                Ok(AgcSetting::Off)
            }
            AgcSetting::Mode(_) => Err(SdrHalError::Unsupported {
                operation,
                feature: "agc",
            }),
        });
        self.record(result)
    }

    fn set_bias_tee(&mut self, _enabled: bool) -> Result<bool, SdrHalError> {
        let result = self
            .usable(Operation::SetBiasTee)
            .and(Err(SdrHalError::Unsupported {
                operation: Operation::SetBiasTee,
                feature: "bias_tee",
            }));
        self.record(result)
    }

    fn start_stream(&mut self) -> Result<Box<dyn StreamReader>, SdrHalError> {
        let result = self.try_start_stream();
        self.record(result)
    }

    fn stop_stream(&mut self) -> Result<(), SdrHalError> {
        if let Some(stream) = self.stream.take() {
            stream.stop();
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
            stream: if !self.closed && self.streaming() {
                StreamState::Streaming
            } else {
                StreamState::Stopped
            },
            applied: self.applied.clone(),
            capabilities_revision: self.capabilities.revision,
            // Reading a file loses nothing; the losses of the original recording are replayed as
            // discontinuities, not counted here.
            sample_loss: vec![LossCounter {
                origin: LossOrigin::DetectedByDriver,
                events: Some(0),
                samples: Some(0),
            }],
            temperature: None,
            bias_tee: None,
            last_error: self.last_error.clone(),
        }
    }
}
