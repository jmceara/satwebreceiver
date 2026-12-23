// SPDX-License-Identifier: GPL-3.0-or-later

//! The stream path: `readStream` on a thread of the driver → bounded ring of pool blocks →
//! `ReadSamples`.
//!
//! SoapySDR is read by the caller, so the driver owns the reading thread (`swr-soapysdr-rx`,
//! acquisition context): it reads into a buffer allocated at the start, copies the samples into a
//! block of the ring shared by the drivers (`drivers/ring.rs`) and goes back to reading, whatever
//! the reader does. When no block is free the samples are dropped and counted
//! (`DetectedByDriver`). An overflow the library reports is counted apart (`ReportedByLibrary`),
//! without a sample count, because the library gives none.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread::{self, JoinHandle, Thread};
use std::time::{Duration, Instant};

use swr_core::{Cf32, Cs16, Cu8, Sample, SampleFormat, SharedBlock};

use crate::contract::{LossCounter, LossOrigin, ReadInfo, SampleBuffer, StreamError, StreamReader};
use crate::drivers::ring::Ring;

use super::library::{LibCode, LibError, LibResult, ReadOutcome, SoapyStream, WireFormat};

/// Samples held by the ring of a stream: 8 MiB in `cf32`, 0.1 s at 10 MS/s.
const RING_SAMPLES: usize = 1 << 20;
/// Bounds of a block, around the transfer size the module reports.
const MIN_BLOCK: usize = 1_024;
const MAX_BLOCK: usize = 65_536;
/// Fewest blocks of a ring.
const MIN_BLOCKS: usize = 16;
/// Timeout given to one `readStream`; bounds the time a stop waits for the thread.
const READ_SLICE: Duration = Duration::from_millis(100);
/// Pause after a timeout that a module returned at once instead of waiting.
const IDLE_PAUSE: Duration = Duration::from_millis(1);
/// Longest wait of a reader between two checks of the stream state, when no wake-up arrives.
const WAIT_SLICE: Duration = Duration::from_millis(5);
/// A receiver delivers samples without pause: a stream silent for this long is taken for a lost
/// unit, because some modules only time out after their unit was unplugged.
pub(crate) const SILENCE_LIMIT: Duration = Duration::from_secs(5);

/// Loss counters of a device since it was opened, one per origin.
#[derive(Debug, Default)]
pub(crate) struct LossTotals {
    library_events: AtomicU64,
    ring_events: AtomicU64,
    ring_samples: AtomicU64,
}

impl LossTotals {
    /// The two counters of the status, each with its origin.
    pub(crate) fn counters(&self) -> Vec<LossCounter> {
        vec![
            LossCounter {
                origin: LossOrigin::ReportedByLibrary,
                events: Some(self.library_events.load(Ordering::Relaxed)),
                samples: None,
            },
            LossCounter {
                origin: LossOrigin::DetectedByDriver,
                events: Some(self.ring_events.load(Ordering::Relaxed)),
                samples: Some(self.ring_samples.load(Ordering::Relaxed)),
            },
        ]
    }
}

/// Size of the ring of a stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RingSize {
    pub(crate) blocks: usize,
    pub(crate) block_samples: usize,
}

impl RingSize {
    /// Blocks of one transfer of the module, and as many as hold [`RING_SAMPLES`].
    pub(crate) fn for_transfer(mtu: Option<usize>) -> Self {
        let block_samples = mtu.unwrap_or(MAX_BLOCK).clamp(MIN_BLOCK, MAX_BLOCK);
        Self {
            blocks: (RING_SAMPLES / block_samples).max(MIN_BLOCKS),
            block_samples,
        }
    }
}

enum Rings {
    Cf32(Ring<Cf32>),
    Cs16(Ring<Cs16>),
    Cu8(Ring<Cu8>),
}

/// How a stream stands, in [`StreamShared::state`].
const RUNNING: u8 = 0;
/// Stopped by the device or by the dropped reader.
const STOPPED: u8 = 1;
/// The unit was lost.
const LOST: u8 = 2;
/// The library or the reading thread failed.
const FAULT: u8 = 3;

/// State shared by the device, the reading thread and the reader of one stream.
pub(crate) struct StreamShared {
    format: SampleFormat,
    rings: Rings,
    state: AtomicU8,
    totals: Arc<LossTotals>,
    /// Why the library ended the stream, for the device status.
    cause: Mutex<Option<LibError>>,
    /// Set with [`LOST`]: Discovery then stops reporting the unit from its open device.
    lost: Arc<AtomicBool>,
    /// Thread of the reader, woken by the reading thread.
    reader_thread: OnceLock<Thread>,
}

impl StreamShared {
    /// Allocates the ring of a new stream. `None` when the pool cannot be allocated.
    pub(crate) fn new(
        format: SampleFormat,
        size: RingSize,
        totals: Arc<LossTotals>,
        lost: Arc<AtomicBool>,
    ) -> Option<Arc<Self>> {
        let RingSize {
            blocks,
            block_samples,
        } = size;
        let rings = match format {
            SampleFormat::Cf32 => Rings::Cf32(Ring::new(blocks, block_samples)?),
            SampleFormat::Cs16 => Rings::Cs16(Ring::new(blocks, block_samples)?),
            SampleFormat::Cu8 => Rings::Cu8(Ring::new(blocks, block_samples)?),
        };
        Some(Arc::new(Self {
            format,
            rings,
            state: AtomicU8::new(RUNNING),
            totals,
            cause: Mutex::new(None),
            lost,
            reader_thread: OnceLock::new(),
        }))
    }

    pub(crate) fn is_running(&self) -> bool {
        self.state.load(Ordering::Acquire) == RUNNING
    }

    /// The failure that ended the stream, if one did.
    pub(crate) fn cause(&self) -> Option<LibError> {
        self.cause
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Ends the stream for the reader and asks the reading thread to finish.
    pub(crate) fn stop(&self) {
        self.state.store(STOPPED, Ordering::Release);
        self.wake();
    }

    /// Ends the stream from the reading thread; a stop already asked for prevails.
    fn end(&self, error: LibError) {
        let state = match error.code {
            LibCode::StreamError | LibCode::Timeout => LOST,
            _ => FAULT,
        };
        if !self.is_running() {
            return;
        }
        *self.cause.lock().unwrap_or_else(PoisonError::into_inner) = Some(error);
        if state == LOST {
            self.lost.store(true, Ordering::Release);
        }
        let _ = self
            .state
            .compare_exchange(RUNNING, state, Ordering::AcqRel, Ordering::Acquire);
        self.wake();
    }

    fn wake(&self) {
        if let Some(thread) = self.reader_thread.get() {
            thread.unpark();
        }
    }

    /// Starts the reading thread on an active stream. The thread deactivates and closes the
    /// stream when it ends, for whatever reason, and returns the result of the deactivation.
    pub(crate) fn spawn(
        self: &Arc<Self>,
        stream: Box<dyn SoapyStream>,
        wire: WireFormat,
        silence_limit: Duration,
    ) -> std::io::Result<JoinHandle<LibResult<()>>> {
        let shared = Arc::clone(self);
        thread::Builder::new()
            .name("swr-soapysdr-rx".to_owned())
            .spawn(move || {
                let end = EndGuard(&shared);
                let mut source = Source {
                    shared: &shared,
                    stream,
                    silence_limit,
                    pending: Pending::default(),
                };
                match (&shared.rings, wire) {
                    (Rings::Cf32(ring), _) => source.run(ring, <[Cf32]>::copy_from_slice),
                    (Rings::Cs16(ring), WireFormat::Cs8) => source.run(ring, widen_all),
                    (Rings::Cs16(ring), _) => source.run(ring, <[Cs16]>::copy_from_slice),
                    (Rings::Cu8(ring), _) => source.run(ring, <[Cu8]>::copy_from_slice),
                }
                let result = source.stream.deactivate();
                drop(source);
                drop(end);
                result
            })
    }
}

/// A signed 8-bit pair, read as raw bytes, at the full scale of `cs16`.
fn from_cs8(raw: Cu8) -> Cs16 {
    let widen = |byte: u8| i16::from(byte.cast_signed()) << 8;
    Cs16 {
        i: widen(raw.i),
        q: widen(raw.q),
    }
}

fn widen_all(out: &mut [Cs16], read: &[Cu8]) {
    for (out, &raw) in out.iter_mut().zip(read) {
        *out = from_cs8(raw);
    }
}

/// Marks the stream as failed when its thread ends without a cause (a panic), so that the reader
/// never waits for a thread that is gone.
struct EndGuard<'a>(&'a StreamShared);

impl Drop for EndGuard<'_> {
    fn drop(&mut self) {
        self.0.end(LibError::new(
            "readStream",
            LibCode::InvalidReply,
            "the reading thread ended",
        ));
    }
}

/// Loss since the last queued block.
#[derive(Clone, Copy, Debug, Default)]
struct Pending {
    samples: u64,
    /// The library reported a loss it does not count: the total is unknown.
    unknown: bool,
}

/// The reading side of one stream, on its thread.
struct Source<'a> {
    shared: &'a StreamShared,
    stream: Box<dyn SoapyStream>,
    silence_limit: Duration,
    pending: Pending,
}

impl Source<'_> {
    /// Reads until the stream is stopped or ends. `W` is the element of the library's buffer.
    fn run<T: Sample, W: Sample>(&mut self, ring: &Ring<T>, convert: impl Fn(&mut [T], &[W]))
    where
        for<'b> SampleBuffer<'b>: From<&'b mut [W]>,
    {
        let mut buffer = vec![W::default(); ring.block_len()];
        let mut last_samples = Instant::now();
        while self.shared.is_running() {
            let asked = Instant::now();
            let outcome = self
                .stream
                .read(SampleBuffer::from(&mut buffer[..]), READ_SLICE);
            let now = Instant::now();
            match outcome {
                Ok(ReadOutcome::Samples {
                    count,
                    overflow_after,
                }) => {
                    let read = &buffer[..count.min(buffer.len())];
                    if !read.is_empty() {
                        last_samples = now;
                        self.queue(ring, read, now, &convert);
                    }
                    if overflow_after {
                        self.library_loss();
                    }
                }
                Ok(ReadOutcome::Overflow | ReadOutcome::Corruption) => {
                    self.library_loss();
                    // The unit is delivering: the loss is not silence.
                    last_samples = now;
                }
                Ok(ReadOutcome::Timeout) => {
                    if now - last_samples >= self.silence_limit {
                        self.shared.end(LibError::new(
                            "readStream",
                            LibCode::Timeout,
                            format!("no samples for {} ms", self.silence_limit.as_millis()),
                        ));
                    } else if now - asked < IDLE_PAUSE {
                        thread::sleep(IDLE_PAUSE);
                    }
                }
                Err(error) => self.shared.end(error),
            }
        }
    }

    fn library_loss(&mut self) {
        self.shared
            .totals
            .library_events
            .fetch_add(1, Ordering::Relaxed);
        self.pending.unknown = true;
    }

    fn queue<T: Sample, W: Sample>(
        &mut self,
        ring: &Ring<T>,
        read: &[W],
        now: Instant,
        convert: &impl Fn(&mut [T], &[W]),
    ) {
        // A count is given only when it is the whole loss.
        let lost = if self.pending.unknown {
            0
        } else {
            self.pending.samples
        };
        let queued = ring.push_with(lost, self.pending.unknown, now, |block| {
            convert(&mut block[..read.len()], read);
            read.len()
        });
        if queued {
            self.pending = Pending::default();
        } else {
            let lost = read.len() as u64;
            let totals = &self.shared.totals;
            totals.ring_events.fetch_add(1, Ordering::Relaxed);
            totals.ring_samples.fetch_add(lost, Ordering::Relaxed);
            self.pending.samples += lost;
        }
        self.shared.wake();
    }
}

/// The block being read and how far.
struct Current<T: Sample> {
    block: SharedBlock<T>,
    offset: usize,
}

enum CurrentBlock {
    None,
    Cf32(Current<Cf32>),
    Cs16(Current<Cs16>),
    Cu8(Current<Cu8>),
}

/// The reader of one stream (`ReadSamples`), owned by the acquisition context.
pub(crate) struct SoapyReader {
    shared: Arc<StreamShared>,
    current: CurrentBlock,
    sequence: u64,
}

impl SoapyReader {
    pub(crate) fn new(shared: Arc<StreamShared>) -> Self {
        Self {
            shared,
            current: CurrentBlock::None,
            sequence: 0,
        }
    }

    /// Copies from the current block, or takes the next one; `None` when nothing is queued.
    fn fill(&mut self, buffer: &mut SampleBuffer<'_>) -> Option<ReadInfo> {
        let current = std::mem::replace(&mut self.current, CurrentBlock::None);
        let (info, rest) = match (&self.shared.rings, buffer) {
            (Rings::Cf32(ring), SampleBuffer::Cf32(out)) => {
                let held = match current {
                    CurrentBlock::Cf32(held) => Some(held),
                    _ => None,
                };
                let (info, rest) = take(ring, held, out)?;
                (info, rest.map(CurrentBlock::Cf32))
            }
            (Rings::Cs16(ring), SampleBuffer::Cs16(out)) => {
                let held = match current {
                    CurrentBlock::Cs16(held) => Some(held),
                    _ => None,
                };
                let (info, rest) = take(ring, held, out)?;
                (info, rest.map(CurrentBlock::Cs16))
            }
            (Rings::Cu8(ring), SampleBuffer::Cu8(out)) => {
                let held = match current {
                    CurrentBlock::Cu8(held) => Some(held),
                    _ => None,
                };
                let (info, rest) = take(ring, held, out)?;
                (info, rest.map(CurrentBlock::Cu8))
            }
            _ => return None,
        };
        self.current = rest.unwrap_or(CurrentBlock::None);
        let info = ReadInfo {
            sequence: self.sequence,
            ..info
        };
        self.sequence += 1;
        Some(info)
    }

    /// Why the stream ended, if it did.
    fn ended(&self) -> Option<StreamError> {
        match self.shared.state.load(Ordering::Acquire) {
            RUNNING => None,
            STOPPED => Some(StreamError::Stopped),
            LOST => Some(StreamError::Disconnected),
            _ => Some(StreamError::Fault),
        }
    }
}

/// Copies from the held block, or from the next queued one; returns the block when some of it is
/// left, so that a block read to its end goes back to the pool at once.
fn take<T: Sample>(
    ring: &Ring<T>,
    held: Option<Current<T>>,
    out: &mut [T],
) -> Option<(ReadInfo, Option<Current<T>>)> {
    let mut info = ReadInfo {
        samples: 0,
        sequence: 0,
        discontinuity: false,
        samples_lost: None,
        received_at: None,
    };
    let mut current = if let Some(held) = held {
        held
    } else {
        let queued = ring.pop()?;
        let metadata = queued.block.metadata();
        info.discontinuity = metadata.discontinuity;
        info.samples_lost = (queued.lost_before > 0).then_some(queued.lost_before);
        info.received_at = metadata.monotonic_time;
        Current {
            block: queued.block,
            offset: 0,
        }
    };
    let left = {
        let block = current.block.read();
        let available = &block.samples()[current.offset..];
        info.samples = available.len().min(out.len());
        out[..info.samples].copy_from_slice(&available[..info.samples]);
        available.len() - info.samples
    };
    current.offset += info.samples;
    Some((info, (left > 0).then_some(current)))
}

impl StreamReader for SoapyReader {
    fn format(&self) -> SampleFormat {
        self.shared.format
    }

    fn read(
        &mut self,
        mut buffer: SampleBuffer<'_>,
        timeout: Duration,
    ) -> Result<ReadInfo, StreamError> {
        if buffer.format() != self.shared.format {
            return Err(StreamError::FormatMismatch {
                expected: self.shared.format,
                found: buffer.format(),
            });
        }
        if buffer.is_empty() {
            return Err(StreamError::EmptyBuffer);
        }
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(error) = self.ended() {
                return Err(error);
            }
            if let Some(info) = self.fill(&mut buffer) {
                return Ok(info);
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(StreamError::Timeout);
            }
            let _ = self.shared.reader_thread.get_or_init(thread::current);
            thread::park_timeout((deadline - now).min(WAIT_SLICE));
        }
    }
}

impl Drop for SoapyReader {
    fn drop(&mut self) {
        // The reading thread sees it within one read and closes the stream.
        let _ = self.shared.state.compare_exchange(
            RUNNING,
            STOPPED,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_follows_the_transfer_of_the_module() {
        let size = |mtu| {
            let ring = RingSize::for_transfer(mtu);
            (ring.blocks, ring.block_samples)
        };
        assert_eq!(size(None), (16, 65_536));
        assert_eq!(size(Some(131_072)), (16, 65_536));
        assert_eq!(size(Some(2_048)), (512, 2_048));
        assert_eq!(size(Some(1)), (1_024, 1_024));
    }

    #[test]
    fn signed_bytes_keep_their_sign_and_scale() {
        let raw = Cu8 { i: 0x80, q: 0x7F };
        assert_eq!(
            from_cs8(raw),
            Cs16 {
                i: -32_768,
                q: 32_512
            }
        );
    }
}
