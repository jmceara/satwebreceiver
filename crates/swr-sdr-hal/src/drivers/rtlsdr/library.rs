// SPDX-License-Identifier: GPL-3.0-or-later

//! Library seam of the RTL-SDR driver: the calls of librtlsdr the driver uses, with Rust types.
//!
//! `ffi` implements it over the native library (feature `driver-rtlsdr` only); `mock` implements it
//! for the tests. Nothing native crosses this boundary: no pointer, no raw return code, no C string.

use std::fmt;
use std::sync::Arc;

use swr_core::Cu8;

/// Return values of librtlsdr, mapped inside `ffi`. The library returns its own `-1` and `-2`,
/// `-EINVAL` for a refused sample rate, and the libusb error codes of `rtlsdr_open`; a value's
/// meaning is the one of the call that returned it (`docs/hardware/rtl-sdr.md#errors`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LibCode {
    /// `-1`: the library's generic failure (also "no unit at this index" for `rtlsdr_open`).
    Failed,
    /// `-2`: a call-specific refusal (stream already running, offset tuning on an R82xx tuner).
    Refused,
    /// `LIBUSB_ERROR_ACCESS` (`-3`).
    Access,
    /// `LIBUSB_ERROR_NO_DEVICE` (`-4`): the unit is gone.
    NoDevice,
    /// `LIBUSB_ERROR_NOT_FOUND` (`-5`).
    NotFound,
    /// `LIBUSB_ERROR_BUSY` (`-6`): the interface is claimed by another program.
    Busy,
    /// `LIBUSB_ERROR_TIMEOUT` (`-7`).
    Timeout,
    /// `-EINVAL`: a value the library refuses (sample rate).
    InvalidValue,
    /// The stream thread could not be started (not a library value).
    Thread,
    /// A value the library does not document; kept for the log.
    Unknown(i32),
}

impl LibCode {
    /// Stable `snake_case` code for `SdrHalError::LibraryError`.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Failed => "failed",
            Self::Refused => "refused",
            Self::Access => "access_denied",
            Self::NoDevice => "no_device",
            Self::NotFound => "not_found",
            Self::Busy => "busy",
            Self::Timeout => "timeout",
            Self::InvalidValue => "invalid_value",
            Self::Thread => "thread_error",
            Self::Unknown(_) => "unknown_error",
        }
    }
}

/// A failed library call: which call and the mapped code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LibError {
    /// Name of the library function.
    pub(crate) call: &'static str,
    pub(crate) code: LibCode,
}

impl LibError {
    pub(crate) const fn new(call: &'static str, code: LibCode) -> Self {
        Self { call, code }
    }
}

impl fmt::Display for LibError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.code {
            LibCode::Unknown(value) => write!(f, "{} returned {value}", self.call),
            code => write!(f, "{} returned {}", self.call, code.as_str()),
        }
    }
}

/// Result of a library call.
pub(crate) type LibResult<T> = Result<T, LibError>;

/// The three USB strings of a unit (`rtlsdr_get_device_usb_strings`, `rtlsdr_get_usb_strings`),
/// bounded and cleaned; empty when the unit has none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct UsbStrings {
    pub(crate) manufacturer: String,
    pub(crate) product: String,
    pub(crate) serial: String,
}

/// Tuner reported by `rtlsdr_get_tuner_type` (`enum rtlsdr_tuner` of the header).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tuner {
    Unknown,
    E4000,
    Fc0012,
    Fc0013,
    Fc2580,
    R820t,
    R828d,
}

impl Tuner {
    /// Name shown in the descriptor and the documents.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::E4000 => "E4000",
            Self::Fc0012 => "FC0012",
            Self::Fc0013 => "FC0013",
            Self::Fc2580 => "FC2580",
            Self::R820t => "R820T",
            Self::R828d => "R828D",
        }
    }

    /// The Rafael Micro tuners (`r82xx`), which share their gain, bandwidth and offset rules.
    pub(crate) fn is_r82xx(self) -> bool {
        matches!(self, Self::R820t | Self::R828d)
    }
}

/// Direct sampling input (`rtlsdr_set_direct_sampling`: 0, 1, 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DirectSampling {
    /// Quadrature sampling through the tuner.
    Off,
    /// The I-ADC input.
    IBranch,
    /// The Q-ADC input.
    QBranch,
}

/// Receiver of the library's buffers: the acquisition context. Called on the stream thread inside
/// the library's event loop; it must not block, allocate or log.
pub(crate) trait TransferSink: Send + Sync {
    /// Takes one buffer of interleaved 8-bit I/Q pairs; `false` asks the library to stop.
    fn on_transfer(&self, samples: &[Cu8]) -> bool;

    /// The callback panicked or received a malformed buffer: the stream is faulted (the library is
    /// asked to stop).
    fn on_panic(&self);
}

/// Whether the stream thread is still inside the library's read loop, for the reader to tell a
/// lost unit from a quiet one.
pub(crate) trait StreamProbe: Send + Sync {
    fn is_streaming(&self) -> bool;
}

/// The library: enumeration and opening.
pub(crate) trait RtlLibrary: Send + Sync + 'static {
    /// An open unit; closed when dropped.
    type Unit: RtlUnit;

    /// `rtlsdr_get_device_count`: units of the library's known USB identifiers.
    fn device_count(&self) -> u32;

    /// `rtlsdr_get_device_usb_strings`: the strings of the unit at `index`, without opening it for
    /// streaming. Fails for a unit the library cannot open briefly (in use elsewhere on Windows).
    fn usb_strings(&self, index: u32) -> LibResult<UsbStrings>;

    /// `rtlsdr_open`.
    fn open(&self, index: u32) -> LibResult<Self::Unit>;
}

/// An open unit. Control calls are serialized by the driver (`&mut self`); the stream runs on a
/// thread the unit owns, inside `rtlsdr_read_async`.
pub(crate) trait RtlUnit: Send + 'static {
    /// `rtlsdr_get_usb_strings` of the open unit.
    fn usb_strings(&mut self) -> LibResult<UsbStrings>;
    /// `rtlsdr_read_eeprom` of one byte.
    fn eeprom_byte(&mut self, offset: u8) -> LibResult<u8>;
    /// `rtlsdr_get_tuner_type`.
    fn tuner(&mut self) -> Tuner;
    /// `rtlsdr_get_tuner_gains`, in tenths of a decibel.
    fn tuner_gains(&mut self) -> LibResult<Vec<i32>>;
    /// `rtlsdr_set_sample_rate`.
    fn set_sample_rate(&mut self, rate: u32) -> LibResult<()>;
    /// `rtlsdr_get_sample_rate`: the rate as applied (the library reports the exact rate its
    /// resampler gives, truncated to whole samples per second).
    fn sample_rate(&mut self) -> u32;
    /// `rtlsdr_set_center_freq`.
    fn set_center_freq(&mut self, hz: u32) -> LibResult<()>;
    /// `rtlsdr_set_freq_correction`, in parts per million. An unchanged value is a success.
    fn set_freq_correction(&mut self, ppm: i32) -> LibResult<()>;
    /// `rtlsdr_set_tuner_bandwidth`; 0 lets the library follow the sample rate.
    fn set_tuner_bandwidth(&mut self, hz: u32) -> LibResult<()>;
    /// `rtlsdr_set_tuner_gain_mode`: `true` for manual gain, `false` for the tuner's AGC.
    fn set_tuner_gain_mode(&mut self, manual: bool) -> LibResult<()>;
    /// `rtlsdr_set_tuner_gain`, in tenths of a decibel.
    fn set_tuner_gain(&mut self, tenths_db: i32) -> LibResult<()>;
    /// `rtlsdr_set_agc_mode`: the RTL2832's digital AGC.
    fn set_rtl_agc(&mut self, enabled: bool) -> LibResult<()>;
    /// `rtlsdr_set_bias_tee` (GPIO 0).
    fn set_bias_tee(&mut self, enabled: bool) -> LibResult<()>;
    /// `rtlsdr_set_direct_sampling`.
    fn set_direct_sampling(&mut self, mode: DirectSampling) -> LibResult<()>;
    /// `rtlsdr_set_offset_tuning`.
    fn set_offset_tuning(&mut self, enabled: bool) -> LibResult<()>;
    /// `rtlsdr_set_testmode`: an 8-bit counter instead of samples.
    fn set_test_mode(&mut self, enabled: bool) -> LibResult<()>;
    /// `rtlsdr_reset_buffer`, before a stream starts.
    fn reset_buffer(&mut self) -> LibResult<()>;
    /// Starts the stream thread, which calls `rtlsdr_read_async` and hands each buffer to `sink`
    /// until `stop_rx`, until the sink returns `false`, or until the library ends the read loop on
    /// its own (unit lost). The unit keeps the sink alive while the stream may call it.
    fn start_rx(&mut self, sink: Arc<dyn TransferSink>) -> LibResult<()>;
    /// Cancels the read loop (`rtlsdr_cancel_async`) and joins the stream thread; the sink is then
    /// released. No callback runs after it returns.
    fn stop_rx(&mut self) -> LibResult<()>;
    /// Whether the stream thread is still inside the read loop.
    fn is_streaming(&self) -> bool;
    /// A probe of [`RtlUnit::is_streaming`] for the reader.
    fn probe(&self) -> Box<dyn StreamProbe>;
}
