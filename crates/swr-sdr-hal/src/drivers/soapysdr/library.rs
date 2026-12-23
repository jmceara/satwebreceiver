// SPDX-License-Identifier: GPL-3.0-or-later

//! Library seam of the SoapySDR driver: the calls of the SoapySDR C API the driver uses, with Rust
//! types.
//!
//! `ffi` implements it over the native library (feature `driver-soapysdr` only); `mock` implements
//! it for the tests. Nothing native crosses this boundary: no pointer, no raw return code, no C
//! string. Every call works on receive channel 0.

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use crate::contract::SampleBuffer;

/// Device arguments as SoapySDR reports them and takes them back (`SoapySDRKwargs`).
pub(crate) type Args = BTreeMap<String, String>;

/// Failures of the library: an exception of a module (`CallFailed`) or a code of `Errors.h`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LibCode {
    /// The C API caught an exception of the library or of a module; the message says which.
    CallFailed,
    Timeout,
    StreamError,
    Corruption,
    Overflow,
    NotSupported,
    TimeError,
    Underflow,
    /// The call succeeded without a handle, or with a value outside its contract.
    InvalidReply,
    /// The installed library has another ABI than the declarations of `ffi`.
    AbiMismatch,
    /// A code `Errors.h` does not list; the value is kept for the log.
    Unknown(i32),
}

impl LibCode {
    /// Stable `snake_case` code for `SdrHalError::LibraryError`.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::CallFailed => "call_failed",
            Self::Timeout => "library_timeout",
            Self::StreamError => "stream_error",
            Self::Corruption => "corruption",
            Self::Overflow => "overflow",
            Self::NotSupported => "not_supported_by_module",
            Self::TimeError => "time_error",
            Self::Underflow => "underflow",
            Self::InvalidReply => "invalid_reply",
            Self::AbiMismatch => "abi_mismatch",
            Self::Unknown(_) => "unknown_error",
        }
    }
}

/// A failed library call: which call, the mapped code and the library's text (bounded).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LibError {
    /// Name of the library function, without the `SoapySDRDevice_` prefix.
    pub(crate) call: &'static str,
    pub(crate) code: LibCode,
    pub(crate) message: String,
}

impl LibError {
    pub(crate) fn new(call: &'static str, code: LibCode, message: impl Into<String>) -> Self {
        Self {
            call,
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for LibError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} failed: {}", self.call, self.code.as_str())?;
        if let LibCode::Unknown(value) = self.code {
            write!(f, " ({value})")?;
        }
        if !self.message.is_empty() {
            write!(f, ": {}", self.message)?;
        }
        Ok(())
    }
}

/// Result of a library call.
pub(crate) type LibResult<T> = Result<T, LibError>;

/// `SoapySDRRange`: a step of 0 means that the module reports none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RawRange {
    pub(crate) min: f64,
    pub(crate) max: f64,
    pub(crate) step: f64,
}

/// A setting a module reports (`SoapySDRArgInfo`), reduced to what the driver uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SettingInfo {
    pub(crate) key: String,
    pub(crate) is_bool: bool,
    /// Reported for the receive channel (`getChannelSettingInfo`) instead of the device.
    pub(crate) channel: bool,
}

/// Element format of a stream (`setupStream`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WireFormat {
    Cf32,
    Cs16,
    Cu8,
    /// Signed 8-bit pairs; the driver converts them to `cs16`.
    Cs8,
}

impl WireFormat {
    /// Name in `Formats.h`.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Cf32 => "CF32",
            Self::Cs16 => "CS16",
            Self::Cu8 => "CU8",
            Self::Cs8 => "CS8",
        }
    }
}

/// What one `readStream` gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ReadOutcome {
    /// Samples written at the start of the buffer.
    Samples {
        count: usize,
        /// `SOAPY_SDR_END_ABRUPT`: samples were lost right after these.
        overflow_after: bool,
    },
    /// No sample within the timeout; the stream still runs.
    Timeout,
    /// `SOAPY_SDR_OVERFLOW`: samples were lost before the next read, count unknown.
    Overflow,
    /// `SOAPY_SDR_CORRUPTION`: the module discarded bad data, count unknown.
    Corruption,
}

/// The library: enumeration and opening.
pub(crate) trait SoapyLibrary: Send + Sync + 'static {
    /// An open unit; closed when dropped, once its streams are closed too.
    type Unit: SoapyUnit;

    /// `enumerate` without a filter.
    fn enumerate(&self) -> LibResult<Vec<Args>>;

    /// `make`.
    fn open(&self, args: &Args) -> LibResult<Self::Unit>;
}

/// An open unit. Control calls are serialized by the driver (`&mut self` for every write); a
/// stream may be read on another thread at the same time.
pub(crate) trait SoapyUnit: Send + 'static {
    /// `getNumChannels` of the receive direction.
    fn receive_channels(&self) -> LibResult<usize>;
    /// `getStreamFormats`.
    fn stream_formats(&self) -> LibResult<Vec<String>>;
    /// `getFrequencyRange`.
    fn frequency_ranges(&self) -> LibResult<Vec<RawRange>>;
    /// `getSampleRateRange`; a discrete rate is a range of one value.
    fn sample_rate_ranges(&self) -> LibResult<Vec<RawRange>>;
    /// `getBandwidthRange`.
    fn bandwidth_ranges(&self) -> LibResult<Vec<RawRange>>;
    /// `listGains` and `getGainElementRange` of each element.
    fn gain_elements(&self) -> LibResult<Vec<(String, RawRange)>>;
    /// `getGainRange`.
    fn gain_range(&self) -> LibResult<RawRange>;
    /// `hasGainMode`.
    fn has_gain_mode(&self) -> LibResult<bool>;
    /// `getSettingInfo` and `getChannelSettingInfo`.
    fn settings(&self) -> LibResult<Vec<SettingInfo>>;

    /// `setFrequency`.
    fn set_frequency(&mut self, hz: f64) -> LibResult<()>;
    /// `getFrequency`.
    fn frequency(&self) -> LibResult<f64>;
    /// `setSampleRate`.
    fn set_sample_rate(&mut self, rate: f64) -> LibResult<()>;
    /// `getSampleRate`.
    fn sample_rate(&self) -> LibResult<f64>;
    /// `setBandwidth`.
    fn set_bandwidth(&mut self, hz: f64) -> LibResult<()>;
    /// `getBandwidth`.
    fn bandwidth(&self) -> LibResult<f64>;
    /// `setGain`: the module distributes the gain over its elements.
    fn set_gain(&mut self, db: f64) -> LibResult<()>;
    /// `getGain`.
    fn gain(&self) -> LibResult<f64>;
    /// `setGainElement`.
    fn set_gain_element(&mut self, name: &str, db: f64) -> LibResult<()>;
    /// `getGainElement`.
    fn gain_element(&self, name: &str) -> LibResult<f64>;
    /// `setGainMode`: `true` is automatic.
    fn set_gain_mode(&mut self, automatic: bool) -> LibResult<()>;
    /// `writeSetting` or `writeChannelSetting` of a boolean setting.
    fn write_bool_setting(&mut self, setting: &SettingInfo, value: bool) -> LibResult<()>;

    /// `setupStream` in the element format, not yet active.
    fn setup_stream(&mut self, format: WireFormat) -> LibResult<Box<dyn SoapyStream>>;
}

/// A stream of an open unit, used by one thread at a time; closed when dropped, before its unit.
pub(crate) trait SoapyStream: Send {
    /// `getStreamMTU`: the most samples one read gives, when the module reports it.
    fn mtu(&self) -> Option<usize>;
    /// `activateStream`.
    fn activate(&mut self) -> LibResult<()>;
    /// `readStream`. The buffer has the element size of the stream's format: `Cu8` for the two
    /// 8-bit formats (raw bytes). An error means that the stream cannot go on.
    fn read(&mut self, buffer: SampleBuffer<'_>, timeout: Duration) -> LibResult<ReadOutcome>;
    /// `deactivateStream`.
    fn deactivate(&mut self) -> LibResult<()>;
}
