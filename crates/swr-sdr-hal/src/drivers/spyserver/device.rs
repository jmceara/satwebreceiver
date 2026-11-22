// SPDX-License-Identifier: GPL-3.0-or-later

//! A connected `SpyServer`: the control operations of the contract as `SET_SETTING` commands, and
//! the read-only mode of a receiver another client controls (ADR-034 decision 5).
//!
//! In control, every applied value is the last one commanded (`SET_SETTING` has no answer). In
//! read-only mode the applied settings are the server's, as its latest `CLIENT_SYNC` reports
//! them (centre and gain; the rate is this client's decimation), and every setting command is
//! refused with `sdr.read_only` after validation; a valid `Configure` is still remembered, and
//! the reader thread re-applies it when the server hands control over.

use std::sync::Arc;
use std::time::Duration;

use crate::contract::{
    AgcSetting, Capabilities, ConnectionState, Device, DeviceDescriptor, DeviceSettings,
    DeviceStatus, GainMode, Hertz, LossCounter, LossOrigin, Operation, SamplesPerSecond,
    StreamReader, StreamState, check_agc, check_frequency, check_gain, check_rate,
    validate_settings,
};
use crate::drivers::net::{Connection, NetLoss, StreamSlot, WireSample};
use crate::error::{AcceptedValues, SdrHalError};

use super::OpenGuard;
use super::capabilities::{build, gain_mode, has_gain, wanted_index};
use super::protocol::{
    DeviceInfo, SETTING_GAIN, SETTING_IQ_DECIMATION, SETTING_IQ_FREQUENCY,
    SETTING_STREAMING_ENABLED, set_setting,
};
use super::sink::{Control, PING_INTERVAL, Wanted};

pub(crate) struct SpyDevice<T: WireSample> {
    descriptor: DeviceDescriptor,
    info: DeviceInfo,
    capabilities: Capabilities,
    control: Arc<Control>,
    /// `None` once closed.
    connection: Option<Connection>,
    slot: Arc<StreamSlot<T>>,
    /// The settings the station asked for last (applied while it controls the receiver).
    wanted: Option<DeviceSettings>,
    inactivity_timeout: Duration,
    last_error: Option<SdrHalError>,
    /// Released when the device closes: the source can be opened again.
    guard: Option<OpenGuard>,
}

impl<T: WireSample> SpyDevice<T> {
    pub(crate) fn open(
        descriptor: DeviceDescriptor,
        info: DeviceInfo,
        control: Arc<Control>,
        connection: Connection,
        slot: Arc<StreamSlot<T>>,
        inactivity_timeout: Duration,
        guard: OpenGuard,
    ) -> Self {
        let device = Self {
            descriptor,
            capabilities: build(&info, T::FORMAT),
            info,
            control,
            connection: Some(connection),
            slot,
            wanted: None,
            inactivity_timeout,
            last_error: None,
            guard: Some(guard),
        };
        device.set_idle_limit(false);
        device
    }

    fn record<R>(&mut self, result: Result<R, SdrHalError>) -> Result<R, SdrHalError> {
        if let Err(error) = &result {
            self.last_error = Some(error.clone());
        }
        result
    }

    /// While the stream is off the server sends only `PONG`s: the silence limit is the
    /// inactivity timeout plus the `PING` interval (ADR-034 decision 4).
    fn set_idle_limit(&self, streaming: bool) {
        if let Some(connection) = &self.connection {
            let limit = if streaming {
                self.inactivity_timeout
            } else {
                self.inactivity_timeout + PING_INTERVAL
            };
            connection.set_inactivity_timeout(limit);
        }
    }

    fn loss(&self) -> Option<SdrHalError> {
        self.connection
            .as_ref()
            .and_then(Connection::loss)
            .map(NetLoss::error)
    }

    fn streaming(&self) -> bool {
        self.slot.is_streaming() && self.loss().is_none()
    }

    fn read_only(&self) -> bool {
        !self.control.in_control()
    }

    fn usable(&self, operation: Operation) -> Result<(), SdrHalError> {
        if self.connection.is_none() {
            return Err(SdrHalError::InvalidState {
                operation,
                reason: "the device is closed",
            });
        }
        self.loss().map_or(Ok(()), Err)
    }

    /// The settings as the server reports them (read-only mode); `None` while its IQ centre
    /// lies outside the receiver's range (nobody tuned it yet).
    fn server_settings(&self) -> Option<DeviceSettings> {
        let sync = self.control.sync();
        let centre = sync.centre(&self.info)?;
        Some(DeviceSettings {
            frequency: Hertz(u64::from(centre)),
            sample_rate: SamplesPerSecond(self.info.rate(self.control.decimation())),
            bandwidth: None,
            gain: gain_mode(&self.info, sync.gain),
            agc: AgcSetting::Off,
            bias_tee: false,
            format: T::FORMAT,
            device_settings: Vec::new(),
        })
    }

    /// The settings applied: the station's while it controls the receiver (the server's when it
    /// took control without settings of its own), the server's in read-only mode.
    fn applied(&self) -> Option<DeviceSettings> {
        if self.read_only() || (self.control.handovers() > 0 && self.wanted.is_none()) {
            self.server_settings()
        } else {
            self.wanted.clone()
        }
    }

    fn configured(&self, operation: Operation) -> Result<DeviceSettings, SdrHalError> {
        self.applied().ok_or(SdrHalError::InvalidState {
            operation,
            reason: "the device is not configured",
        })
    }

    fn refuse_if_read_only(&self) -> Result<(), SdrHalError> {
        if self.read_only() {
            Err(SdrHalError::ReadOnly)
        } else {
            Ok(())
        }
    }

    fn send(&mut self, operation: Operation, setting: u32, value: u32) -> Result<(), SdrHalError> {
        let Some(connection) = self.connection.as_mut() else {
            return Err(SdrHalError::InvalidState {
                operation,
                reason: "the device is closed",
            });
        };
        connection.send(&set_setting(setting, value))
    }

    fn out_of_range(&self, operation: Operation, setting: &str) -> SdrHalError {
        let accepted = match setting {
            "sample_rate" => {
                AcceptedValues::SamplesPerSecond(self.capabilities.sample_rates.clone())
            }
            _ => AcceptedValues::Hertz(self.capabilities.frequencies.clone()),
        };
        SdrHalError::OutOfRange {
            operation,
            setting: setting.to_owned(),
            accepted,
        }
    }

    /// The compact form the reader re-applies at a hand-over.
    fn to_wanted(
        &self,
        operation: Operation,
        settings: &DeviceSettings,
    ) -> Result<Wanted, SdrHalError> {
        let frequency = u32::try_from(settings.frequency.0)
            .map_err(|_| self.out_of_range(operation, "frequency"))?;
        let decimation = self
            .info
            .decimation_of(settings.sample_rate.0)
            .ok_or_else(|| self.out_of_range(operation, "sample_rate"))?;
        let gain = has_gain(&self.info).then(|| wanted_index(&settings.gain, 0));
        Ok(Wanted {
            frequency,
            decimation,
            gain,
        })
    }

    /// Records `settings` as the station's: applied now in control, at a hand-over otherwise.
    fn remember(
        &mut self,
        operation: Operation,
        settings: DeviceSettings,
    ) -> Result<Wanted, SdrHalError> {
        let wanted = self.to_wanted(operation, &settings)?;
        self.control.set_wanted(wanted);
        self.wanted = Some(settings);
        Ok(wanted)
    }

    fn try_configure(&mut self, settings: &DeviceSettings) -> Result<DeviceSettings, SdrHalError> {
        let operation = Operation::Configure;
        self.usable(operation)?;
        validate_settings(&self.capabilities, settings)?;
        let mut applied = settings.clone();
        applied.bandwidth = None;
        applied.gain = gain_mode(&self.info, wanted_index(&settings.gain, 0));
        let wanted = self.to_wanted(operation, &applied)?;
        if self.read_only() {
            // Kept for the hand-over of control (ADR-034 decision 5 b), refused now.
            self.control.set_wanted(wanted);
            self.wanted = Some(applied);
            return Err(SdrHalError::ReadOnly);
        }
        if self.streaming() {
            return Err(SdrHalError::InvalidState {
                operation,
                reason: "the stream is running",
            });
        }
        // From here the server changes; a failed write ends the connection.
        self.wanted = None;
        self.send(operation, SETTING_IQ_DECIMATION, wanted.decimation)?;
        self.control.set_decimation(wanted.decimation);
        self.send(operation, SETTING_IQ_FREQUENCY, wanted.frequency)?;
        if let Some(gain) = wanted.gain {
            self.send(operation, SETTING_GAIN, gain)?;
        }
        self.remember(operation, applied.clone())?;
        Ok(applied)
    }

    fn try_set_frequency(&mut self, frequency: Hertz) -> Result<Hertz, SdrHalError> {
        let operation = Operation::SetFrequency;
        self.usable(operation)?;
        check_frequency(&self.capabilities, operation, frequency)?;
        let mut settings = self.configured(operation)?;
        self.refuse_if_read_only()?;
        let hz =
            u32::try_from(frequency.0).map_err(|_| self.out_of_range(operation, "frequency"))?;
        self.send(operation, SETTING_IQ_FREQUENCY, hz)?;
        settings.frequency = frequency;
        self.remember(operation, settings)?;
        Ok(frequency)
    }

    fn try_set_sample_rate(
        &mut self,
        rate: SamplesPerSecond,
    ) -> Result<SamplesPerSecond, SdrHalError> {
        let operation = Operation::SetSampleRate;
        self.usable(operation)?;
        check_rate(&self.capabilities, operation, rate)?;
        let mut settings = self.configured(operation)?;
        self.refuse_if_read_only()?;
        if self.streaming() {
            return Err(SdrHalError::InvalidState {
                operation,
                reason: "the setting cannot change while streaming",
            });
        }
        let decimation = self
            .info
            .decimation_of(rate.0)
            .ok_or_else(|| self.out_of_range(operation, "sample_rate"))?;
        self.send(operation, SETTING_IQ_DECIMATION, decimation)?;
        self.control.set_decimation(decimation);
        settings.sample_rate = rate;
        self.remember(operation, settings)?;
        Ok(rate)
    }

    fn try_set_gain(&mut self, gain: &GainMode) -> Result<GainMode, SdrHalError> {
        let operation = Operation::SetGain;
        self.usable(operation)?;
        check_gain(&self.capabilities, operation, gain)?;
        let mut settings = self.configured(operation)?;
        self.refuse_if_read_only()?;
        let applied = if has_gain(&self.info) {
            let current = wanted_index(&settings.gain, 0);
            let index = wanted_index(gain, current);
            self.send(operation, SETTING_GAIN, index)?;
            gain_mode(&self.info, index)
        } else {
            gain_mode(&self.info, 0)
        };
        settings.gain = applied.clone();
        self.remember(operation, settings)?;
        Ok(applied)
    }

    /// AGC, Bias-T and bandwidth: protocol 2.0.1700 has no command for them.
    fn unsupported<R>(
        &self,
        operation: Operation,
        feature: &'static str,
    ) -> Result<R, SdrHalError> {
        self.usable(operation)?;
        Err(SdrHalError::Unsupported { operation, feature })
    }

    fn try_set_agc(&mut self, agc: &AgcSetting) -> Result<AgcSetting, SdrHalError> {
        let operation = Operation::SetAgc;
        self.usable(operation)?;
        check_agc(&self.capabilities, operation, agc)?;
        self.configured(operation)?;
        self.refuse_if_read_only()?;
        Ok(AgcSetting::Off)
    }

    fn try_start_stream(&mut self) -> Result<Box<dyn StreamReader>, SdrHalError> {
        let operation = Operation::StartStream;
        self.usable(operation)?;
        self.configured(operation)?;
        if self.slot.is_streaming() {
            return Err(SdrHalError::InvalidState {
                operation,
                reason: "the stream is already running",
            });
        }
        let reader = self.slot.start()?;
        // Streaming is a per-client choice: allowed in read-only mode too.
        if let Err(error) = self.send(operation, SETTING_STREAMING_ENABLED, 1) {
            self.slot.stop();
            return Err(error);
        }
        self.set_idle_limit(true);
        Ok(Box::new(reader))
    }

    fn close(&mut self) {
        self.slot.stop();
        if let Some(mut connection) = self.connection.take() {
            connection.close();
        }
        self.guard = None;
    }
}

impl<T: WireSample> Drop for SpyDevice<T> {
    fn drop(&mut self) {
        self.close();
    }
}

impl<T: WireSample> Device for SpyDevice<T> {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn disconnect(&mut self) -> Result<(), SdrHalError> {
        self.close();
        Ok(())
    }

    fn configure(&mut self, settings: &DeviceSettings) -> Result<DeviceSettings, SdrHalError> {
        let result = self.try_configure(settings);
        self.record(result)
    }

    fn set_frequency(&mut self, frequency: Hertz) -> Result<Hertz, SdrHalError> {
        let result = self.try_set_frequency(frequency);
        self.record(result)
    }

    fn set_sample_rate(&mut self, rate: SamplesPerSecond) -> Result<SamplesPerSecond, SdrHalError> {
        let result = self.try_set_sample_rate(rate);
        self.record(result)
    }

    fn set_bandwidth(&mut self, _bandwidth: Option<Hertz>) -> Result<Option<Hertz>, SdrHalError> {
        let result = self.unsupported(Operation::SetBandwidth, "bandwidth");
        self.record(result)
    }

    fn set_gain(&mut self, gain: &GainMode) -> Result<GainMode, SdrHalError> {
        let result = self.try_set_gain(gain);
        self.record(result)
    }

    fn set_agc(&mut self, agc: &AgcSetting) -> Result<AgcSetting, SdrHalError> {
        let result = self.try_set_agc(agc);
        self.record(result)
    }

    fn set_bias_tee(&mut self, enabled: bool) -> Result<bool, SdrHalError> {
        let _ = enabled;
        let result = self.unsupported(Operation::SetBiasTee, "bias_tee");
        self.record(result)
    }

    fn start_stream(&mut self) -> Result<Box<dyn StreamReader>, SdrHalError> {
        let result = self.try_start_stream();
        self.record(result)
    }

    fn stop_stream(&mut self) -> Result<(), SdrHalError> {
        let was_streaming = self.slot.is_streaming();
        self.slot.stop();
        if was_streaming && self.usable(Operation::StopStream).is_ok() {
            // Saves the bandwidth; a failed write ends the connection, reported by the status.
            let _ = self.send(Operation::StopStream, SETTING_STREAMING_ENABLED, 0);
            self.set_idle_limit(false);
        }
        Ok(())
    }

    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    fn status(&self) -> DeviceStatus {
        let loss = self.loss();
        let connection = if self.connection.is_none() {
            ConnectionState::Closed
        } else if loss.is_some() {
            ConnectionState::Lost
        } else {
            ConnectionState::Connected
        };
        let stream = if self.streaming() {
            StreamState::Streaming
        } else {
            StreamState::Stopped
        };
        let (events, samples) = self.control.gaps();
        DeviceStatus {
            read_only: self.read_only(),
            connection,
            stream,
            applied: self.applied(),
            capabilities_revision: self.capabilities.revision,
            // Messages the server's sequence numbers show lost upstream, then the station's ring.
            sample_loss: vec![
                LossCounter {
                    origin: LossOrigin::DetectedByDriver,
                    events: Some(events),
                    samples: Some(samples),
                },
                self.slot.loss_counter(),
            ],
            temperature: None,
            bias_tee: None,
            last_error: loss.or_else(|| self.last_error.clone()),
        }
    }
}
