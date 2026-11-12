// SPDX-License-Identifier: GPL-3.0-or-later

//! The reader of a played file: reads the samples of the data file into the caller's buffer at
//! real-time pace or as fast as the consumers take them, marks the recorded losses as
//! discontinuities, and loops or ends at the end of the file.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use swr_core::SampleFormat;

use crate::contract::{ReadInfo, SampleBuffer, StreamError, StreamReader};

/// Bytes read from the file at once (allocated when the stream starts, never on a read).
const CHUNK_BYTES: usize = 256 * 1024;
/// Longest sleep of a waiting read, so that a stop is seen quickly.
const WAIT_SLICE: Duration = Duration::from_millis(10);

/// How a played file is paced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilePacing {
    /// At the recorded sample rate by the monotonic clock.
    RealTime,
    /// As fast as the consumers take the samples (tests, batch processing).
    Fast,
}

impl FilePacing {
    /// Stable name (`real_time`, `fast`), the value of the device setting `pacing`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::RealTime => "real_time",
            Self::Fast => "fast",
        }
    }

    pub(crate) fn parse(name: &str) -> Option<Self> {
        match name {
            "real_time" => Some(Self::RealTime),
            "fast" => Some(Self::Fast),
            _ => None,
        }
    }
}

/// Shared stop flag of a stream (set by `StopStream`, `Disconnect` and the drop of the device).
#[derive(Debug, Default)]
pub(crate) struct StreamControl {
    stopped: AtomicBool,
}

impl StreamControl {
    pub(crate) fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
    }

    pub(crate) fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }
}

/// What the reader plays.
pub(crate) struct Playback {
    pub(crate) file: File,
    pub(crate) format: SampleFormat,
    pub(crate) rate: u64,
    pub(crate) pacing: FilePacing,
    pub(crate) looping: bool,
    /// Sample indexes of the recorded losses, sorted.
    pub(crate) losses: Vec<u64>,
    pub(crate) control: Arc<StreamControl>,
}

pub(crate) struct FileReader {
    playback: Playback,
    chunk: Vec<u8>,
    /// Samples in the file (whole samples only).
    total: u64,
    /// Next sample of the file.
    position: u64,
    /// Samples delivered since the start (across loops), for the pacing clock.
    delivered: u64,
    next_loss: usize,
    /// A discontinuity is due on the next read (a loop restarted the file).
    pending: bool,
    start: Instant,
    sequence: u64,
}

impl FileReader {
    pub(crate) fn new(playback: Playback, total_bytes: u64) -> Self {
        let size = u64::try_from(playback.format.bytes_per_sample()).unwrap_or(1);
        Self {
            chunk: vec![0; CHUNK_BYTES],
            total: total_bytes / size,
            position: 0,
            delivered: 0,
            next_loss: 0,
            pending: false,
            start: Instant::now(),
            sequence: 0,
            playback,
        }
    }

    /// Samples of the timeline due at `now` (real-time pacing).
    fn due(&self, now: Instant) -> u64 {
        let elapsed = now.saturating_duration_since(self.start).as_nanos();
        let due = elapsed * u128::from(self.playback.rate) / 1_000_000_000;
        u64::try_from(due).unwrap_or(u64::MAX)
    }

    /// Time of the sample at `position` of the timeline.
    fn time_of(&self, position: u64) -> Instant {
        let nanos = u128::from(position) * 1_000_000_000 / u128::from(self.playback.rate.max(1));
        self.start + Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX))
    }

    /// Restarts the file for a loop.
    fn rewind(&mut self) -> Result<(), StreamError> {
        self.playback
            .file
            .seek(SeekFrom::Start(0))
            .map_err(|_| StreamError::Fault)?;
        self.position = 0;
        self.next_loss = 0;
        self.pending = true;
        Ok(())
    }

    /// Reads `count` samples into `buffer` from the current position.
    fn fill(&mut self, buffer: SampleBuffer<'_>, count: usize) -> Result<(), StreamError> {
        let size = self.playback.format.bytes_per_sample();
        let per_chunk = CHUNK_BYTES / size;
        let mut done = 0;
        let mut buffer = buffer;
        while done < count {
            let n = (count - done).min(per_chunk);
            let bytes = &mut self.chunk[..n * size];
            self.playback
                .file
                .read_exact(bytes)
                .map_err(|_| StreamError::Fault)?;
            decode(bytes, &mut buffer, done, n);
            done += n;
        }
        Ok(())
    }
}

/// Converts `n` little-endian samples of `bytes` into `buffer` from index `at`.
fn decode(bytes: &[u8], buffer: &mut SampleBuffer<'_>, at: usize, n: usize) {
    match buffer {
        SampleBuffer::Cu8(out) => {
            for (sample, pair) in out[at..at + n].iter_mut().zip(bytes.as_chunks::<2>().0) {
                sample.i = pair[0];
                sample.q = pair[1];
            }
        }
        SampleBuffer::Cs16(out) => {
            for (sample, quad) in out[at..at + n].iter_mut().zip(bytes.as_chunks::<4>().0) {
                sample.i = i16::from_le_bytes([quad[0], quad[1]]);
                sample.q = i16::from_le_bytes([quad[2], quad[3]]);
            }
        }
        SampleBuffer::Cf32(out) => {
            for (sample, eight) in out[at..at + n].iter_mut().zip(bytes.as_chunks::<8>().0) {
                sample.re = f32::from_le_bytes([eight[0], eight[1], eight[2], eight[3]]);
                sample.im = f32::from_le_bytes([eight[4], eight[5], eight[6], eight[7]]);
            }
        }
    }
}

impl Drop for FileReader {
    fn drop(&mut self) {
        self.playback.control.stop();
    }
}

impl StreamReader for FileReader {
    fn format(&self) -> SampleFormat {
        self.playback.format
    }

    fn paced_by_consumers(&self) -> bool {
        self.playback.pacing == FilePacing::Fast
    }

    fn read(
        &mut self,
        buffer: SampleBuffer<'_>,
        timeout: Duration,
    ) -> Result<ReadInfo, StreamError> {
        if self.playback.control.is_stopped() {
            return Err(StreamError::Stopped);
        }
        if buffer.format() != self.playback.format {
            return Err(StreamError::FormatMismatch {
                expected: self.playback.format,
                found: buffer.format(),
            });
        }
        if buffer.is_empty() {
            return Err(StreamError::EmptyBuffer);
        }
        if self.position >= self.total {
            if !self.playback.looping || self.total == 0 {
                return Err(StreamError::EndOfStream);
            }
            self.rewind()?;
        }
        // A recorded loss lands on the first sample of a read.
        let mut discontinuity = std::mem::take(&mut self.pending);
        let losses = &self.playback.losses;
        while self.next_loss < losses.len() && losses[self.next_loss] <= self.position {
            discontinuity |= losses[self.next_loss] == self.position;
            self.next_loss += 1;
        }
        let until_loss = losses
            .get(self.next_loss)
            .map_or(u64::MAX, |&next| next - self.position);
        let capacity = u64::try_from(buffer.len()).unwrap_or(u64::MAX);
        let mut wanted = capacity.min(self.total - self.position).min(until_loss);
        let first = self.time_of(self.delivered);
        if self.playback.pacing == FilePacing::RealTime {
            let deadline = Instant::now() + timeout;
            loop {
                if self.playback.control.is_stopped() {
                    return Err(StreamError::Stopped);
                }
                let now = Instant::now();
                let available = self.due(now).saturating_sub(self.delivered);
                if available >= wanted {
                    break;
                }
                if now >= deadline {
                    if available == 0 {
                        // The losses already passed stay pending for the next read.
                        self.pending = discontinuity;
                        return Err(StreamError::Timeout);
                    }
                    wanted = available;
                    break;
                }
                #[allow(clippy::cast_precision_loss)] // sample counts far below 2^53
                let missing = Duration::from_secs_f64(
                    (wanted - available) as f64 / self.playback.rate.max(1) as f64,
                );
                thread::sleep(missing.min(deadline - now).min(WAIT_SLICE));
            }
        }
        let count = usize::try_from(wanted).unwrap_or(usize::MAX);
        self.fill(buffer, count)?;
        self.position += wanted;
        self.delivered += wanted;
        let info = ReadInfo {
            samples: count,
            sequence: self.sequence,
            discontinuity,
            samples_lost: None,
            received_at: (self.playback.pacing == FilePacing::RealTime).then_some(first),
        };
        self.sequence += 1;
        Ok(info)
    }
}
