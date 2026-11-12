// SPDX-License-Identifier: GPL-3.0-or-later

//! The stream reader: `ReadSamples`, on the acquisition context.
//!
//! Nothing here allocates: the caller provides the buffer, the result and the errors are plain
//! `Copy` data.

use std::fmt;
use std::time::{Duration, Instant};

use swr_core::{Cf32, Cs16, Cu8, SampleFormat};

/// A caller-provided buffer of samples in the format of the stream.
#[derive(Debug)]
pub enum SampleBuffer<'a> {
    /// Offset-binary 8-bit samples.
    Cu8(&'a mut [Cu8]),
    /// Signed 16-bit samples.
    Cs16(&'a mut [Cs16]),
    /// 32-bit float samples.
    Cf32(&'a mut [Cf32]),
}

impl SampleBuffer<'_> {
    /// Format of the buffer.
    #[must_use]
    pub fn format(&self) -> SampleFormat {
        match self {
            Self::Cu8(_) => SampleFormat::Cu8,
            Self::Cs16(_) => SampleFormat::Cs16,
            Self::Cf32(_) => SampleFormat::Cf32,
        }
    }

    /// Capacity of the buffer, in samples.
    #[must_use]
    pub fn len(&self) -> usize {
        match self {
            Self::Cu8(b) => b.len(),
            Self::Cs16(b) => b.len(),
            Self::Cf32(b) => b.len(),
        }
    }

    /// Whether the buffer holds no sample.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl<'a> From<&'a mut [Cu8]> for SampleBuffer<'a> {
    fn from(buffer: &'a mut [Cu8]) -> Self {
        Self::Cu8(buffer)
    }
}

impl<'a> From<&'a mut [Cs16]> for SampleBuffer<'a> {
    fn from(buffer: &'a mut [Cs16]) -> Self {
        Self::Cs16(buffer)
    }
}

impl<'a> From<&'a mut [Cf32]> for SampleBuffer<'a> {
    fn from(buffer: &'a mut [Cf32]) -> Self {
        Self::Cf32(buffer)
    }
}

/// Result of one `ReadSamples`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadInfo {
    /// Samples written at the start of the buffer; at least 1.
    pub samples: usize,
    /// Sequence number of this read in the stream, from 0, incremented once per read.
    pub sequence: u64,
    /// Samples were lost between the previous read and this one.
    pub discontinuity: bool,
    /// Samples lost before this read, when the count is known; `None` when unknown or no loss.
    pub samples_lost: Option<u64>,
    /// Monotonic time at which the driver received the first sample, when it knows it.
    pub received_at: Option<Instant>,
}

/// Errors of `ReadSamples`. `Copy` and allocation-free; they convert into
/// [`SdrHalError`](crate::SdrHalError) outside the acquisition context.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamError {
    /// No sample arrived within the timeout; the stream is still running and the read may be
    /// repeated.
    Timeout,
    /// The stream was stopped (`StopStream`, `Disconnect`, or the device dropped); the reader is
    /// finished.
    Stopped,
    /// The unit was lost; the reader is finished.
    Disconnected,
    /// The buffer is not in the format of the stream; nothing was read.
    FormatMismatch {
        /// Format of the stream.
        expected: SampleFormat,
        /// Format of the buffer.
        found: SampleFormat,
    },
    /// The buffer has no room for a sample.
    EmptyBuffer,
    /// The driver or the library failed; the reader is finished. The cause is in the device
    /// status (`last_error`).
    Fault,
    /// A finite source (an IQ file played back, task 065) delivered its last sample; the reader
    /// is finished. Not a loss of the device: nothing is reconnected.
    EndOfStream,
}

impl StreamError {
    /// Whether the reader can be used again after this error.
    #[must_use]
    pub fn is_recoverable(self) -> bool {
        matches!(
            self,
            Self::Timeout | Self::FormatMismatch { .. } | Self::EmptyBuffer
        )
    }
}

impl fmt::Display for StreamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout => f.write_str("no sample arrived within the timeout"),
            Self::Stopped => f.write_str("the stream is stopped"),
            Self::Disconnected => f.write_str("the device was disconnected"),
            Self::FormatMismatch { expected, found } => {
                write!(
                    f,
                    "the stream delivers {expected}, the buffer holds {found}"
                )
            }
            Self::EmptyBuffer => f.write_str("the buffer has no room for a sample"),
            Self::Fault => f.write_str("the driver failed while streaming"),
            Self::EndOfStream => f.write_str("the source has no more samples"),
        }
    }
}

impl std::error::Error for StreamError {}

/// The single reader of a running stream, obtained from `StartStream`.
///
/// Owned and used by the acquisition context, on another thread than the control operations of
/// the device. Dropping the reader stops the stream, like `StopStream`.
pub trait StreamReader: Send {
    /// Sample format of the stream; fixed for the life of the reader.
    fn format(&self) -> SampleFormat;

    /// `ReadSamples`: blocks until samples are available or `timeout` elapses, then writes up to
    /// `buffer.len()` samples at the start of `buffer`. Never allocates.
    ///
    /// # Errors
    ///
    /// [`StreamError`]: `Timeout` (retry), `FormatMismatch` and `EmptyBuffer` (caller error,
    /// nothing read), `Stopped`, `Disconnected` and `Fault` (the reader is finished).
    fn read(
        &mut self,
        buffer: SampleBuffer<'_>,
        timeout: Duration,
    ) -> Result<ReadInfo, StreamError>;

    /// Whether the source runs at the pace of its consumers instead of a clock of its own: an IQ
    /// file played back as fast as possible (task 065). The acquisition stage then waits for room
    /// before each read instead of dropping, the one case where the producer may wait. `false`
    /// for every receiver.
    fn paced_by_consumers(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffers_report_format_and_length() {
        let mut cu8 = [Cu8::default(); 3];
        let buffer = SampleBuffer::from(&mut cu8[..]);
        assert_eq!(buffer.format(), SampleFormat::Cu8);
        assert_eq!(buffer.len(), 3);
        let mut cf32: [Cf32; 0] = [];
        let buffer = SampleBuffer::from(&mut cf32[..]);
        assert_eq!(buffer.format(), SampleFormat::Cf32);
        assert!(buffer.is_empty());
        let mut signed = [Cs16::default(); 2];
        assert_eq!(
            SampleBuffer::from(&mut signed[..]).format(),
            SampleFormat::Cs16
        );
    }

    #[test]
    fn only_caller_errors_and_timeouts_are_recoverable() {
        assert!(StreamError::Timeout.is_recoverable());
        assert!(StreamError::EmptyBuffer.is_recoverable());
        assert!(
            StreamError::FormatMismatch {
                expected: SampleFormat::Cu8,
                found: SampleFormat::Cf32
            }
            .is_recoverable()
        );
        assert!(!StreamError::Stopped.is_recoverable());
        assert!(!StreamError::Disconnected.is_recoverable());
        assert!(!StreamError::Fault.is_recoverable());
    }
}
