// SPDX-License-Identifier: GPL-3.0-or-later

//! Library seam of the Airspy driver: the calls of libairspy the driver uses, with Rust types.
//!
//! `ffi` implements it over the native library (feature `driver-airspy` only); `mock` implements it
//! for the tests. Nothing native crosses this boundary: no pointer, no raw return code, no C string.

use std::fmt;

use swr_core::{Cf32, Cs16};

/// Return codes of libairspy (`enum airspy_error` of the header), mapped inside `ffi`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LibCode {
    InvalidParam,
    NotFound,
    Busy,
    NoMemory,
    Unsupported,
    Usb,
    Thread,
    StreamingThread,
    StreamingStopped,
    Other,
    /// A code the header does not list; the value is kept for the log.
    Unknown(i32),
}

impl LibCode {
    /// Stable `snake_case` code for `SdrHalError::LibraryError`.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::InvalidParam => "invalid_param",
            Self::NotFound => "not_found",
            Self::Busy => "busy",
            Self::NoMemory => "no_memory",
            Self::Unsupported => "unsupported_by_library",
            Self::Usb => "usb_error",
            Self::Thread => "thread_error",
            Self::StreamingThread => "streaming_thread_error",
            Self::StreamingStopped => "streaming_stopped",
            Self::Other => "other_error",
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

/// Sample types the driver requests (`enum airspy_sample_type`); the real-only and raw types are
/// not used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SampleType {
    /// `AIRSPY_SAMPLE_FLOAT32_IQ`.
    Float32Iq,
    /// `AIRSPY_SAMPLE_INT16_IQ`.
    Int16Iq,
}

/// The samples of one library transfer, typed by the requested sample type.
#[derive(Debug)]
pub(crate) enum TransferSamples<'a> {
    Cf32(&'a [Cf32]),
    Cs16(&'a [Cs16]),
}

/// One transfer handed to the callback.
#[derive(Debug)]
pub(crate) struct Transfer<'a> {
    pub(crate) samples: TransferSamples<'a>,
    /// Samples the library reports dropped before this transfer (`dropped_samples`).
    pub(crate) dropped_samples: u64,
}

/// Receiver of the library's transfers: the acquisition context. Called on a library thread; it
/// must not block, allocate or log.
pub(crate) trait TransferSink: Send + Sync {
    /// Takes one transfer; `false` asks the library to stop the stream.
    fn on_transfer(&self, transfer: &Transfer<'_>) -> bool;

    /// The callback panicked: the stream is faulted (the library is asked to stop).
    fn on_panic(&self);
}

/// Whether the library still streams, for the reader to tell a lost unit from a quiet one.
pub(crate) trait StreamProbe: Send + Sync {
    /// `airspy_is_streaming`.
    fn is_streaming(&self) -> bool;
}

/// The library: enumeration and opening.
pub(crate) trait AirspyLibrary: Send + Sync + 'static {
    /// An open unit; closed when dropped.
    type Unit: AirspyUnit;

    /// `airspy_list_devices`: serial numbers of the units the library sees.
    fn list_serials(&self) -> LibResult<Vec<u64>>;

    /// `airspy_open_sn`.
    fn open(&self, serial: u64) -> LibResult<Self::Unit>;
}

/// An open unit. Control calls are serialized by the driver (`&mut self`); the stream runs on the
/// library's own threads.
pub(crate) trait AirspyUnit: Send + 'static {
    /// `airspy_board_id_read`.
    fn board_id(&mut self) -> LibResult<u8>;
    /// `airspy_board_id_name` of a board identifier.
    fn board_name(&self, board_id: u8) -> String;
    /// `airspy_version_string_read`: the firmware version string.
    fn firmware_version(&mut self) -> LibResult<String>;
    /// `airspy_get_samplerates`: the sample rates of the unit, in samples per second.
    fn sample_rates(&mut self) -> LibResult<Vec<u32>>;
    /// `airspy_set_samplerate`, by value.
    fn set_sample_rate(&mut self, rate: u32) -> LibResult<()>;
    /// `airspy_set_sample_type`.
    fn set_sample_type(&mut self, sample_type: SampleType) -> LibResult<()>;
    /// `airspy_set_freq`.
    fn set_frequency(&mut self, hz: u32) -> LibResult<()>;
    /// `airspy_set_lna_gain`.
    fn set_lna_gain(&mut self, value: u8) -> LibResult<()>;
    /// `airspy_set_mixer_gain`.
    fn set_mixer_gain(&mut self, value: u8) -> LibResult<()>;
    /// `airspy_set_vga_gain`.
    fn set_vga_gain(&mut self, value: u8) -> LibResult<()>;
    /// `airspy_set_lna_agc`.
    fn set_lna_agc(&mut self, enabled: bool) -> LibResult<()>;
    /// `airspy_set_mixer_agc`.
    fn set_mixer_agc(&mut self, enabled: bool) -> LibResult<()>;
    /// `airspy_set_linearity_gain`.
    fn set_linearity_gain(&mut self, value: u8) -> LibResult<()>;
    /// `airspy_set_sensitivity_gain`.
    fn set_sensitivity_gain(&mut self, value: u8) -> LibResult<()>;
    /// `airspy_set_rf_bias`.
    fn set_rf_bias(&mut self, enabled: bool) -> LibResult<()>;
    /// `airspy_set_packing`.
    fn set_packing(&mut self, enabled: bool) -> LibResult<()>;
    /// `airspy_start_rx`: transfers go to `sink` until `stop_rx`, or until the sink returns
    /// `false`. The unit keeps the sink alive while the stream may call it.
    fn start_rx(&mut self, sink: std::sync::Arc<dyn TransferSink>) -> LibResult<()>;
    /// `airspy_stop_rx`: returns after the library threads have ended; the sink is then released.
    fn stop_rx(&mut self) -> LibResult<()>;
    /// `airspy_is_streaming`.
    fn is_streaming(&self) -> bool;
    /// A probe of `airspy_is_streaming` for the reader. The driver stops using it before it stops
    /// the stream or closes the unit.
    fn probe(&self) -> Box<dyn StreamProbe>;
}
