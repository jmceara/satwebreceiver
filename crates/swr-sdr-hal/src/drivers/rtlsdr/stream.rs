// SPDX-License-Identifier: GPL-3.0-or-later

//! The stream path: library callback → bounded ring of pool blocks → `ReadSamples`.
//!
//! The callback (acquisition context: the stream thread, inside `rtlsdr_read_async`) copies each
//! buffer into blocks of the ring shared by the native drivers (`drivers/ring.rs`) and returns; it
//! never blocks, allocates or logs. When no block is free the buffer, or its remaining part, is
//! dropped and counted (`DetectedByDriver`). The library reports no loss of its own: that origin is
//! declared not observable, never zero.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use swr_core::{BlockMetadata, Cu8, SampleFormat, SharedBlock};

use crate::contract::{LossCounter, LossOrigin, ReadInfo, SampleBuffer, StreamError, StreamReader};
use crate::drivers::ring::Ring;

use super::library::{StreamProbe, TransferSink};

/// Blocks of the ring: 64 blocks of 32 768 samples hold 4 MiB, about 0.87 s at 2.4 MS/s.
pub(crate) const RING_BLOCKS: usize = 64;
/// Samples per block: one library buffer (65 536 bytes, `ffi::TRANSFER_BYTES`). A larger buffer
/// spans several blocks.
pub(crate) const BLOCK_SAMPLES: usize = 32_768;
/// Longest wait of a read between two checks of the stream state, when no wake-up arrives.
const WAIT_SLICE: Duration = Duration::from_millis(5);

/// Loss counters of a device since it was opened.
#[derive(Debug, Default)]
pub(crate) struct LossTotals {
    ring_events: AtomicU64,
    ring_samples: AtomicU64,
}

impl LossTotals {
    /// The counters of the status: the driver's, and the library side as not observable.
    pub(crate) fn counters(&self) -> Vec<LossCounter> {
        vec![
            LossCounter {
                origin: LossOrigin::DetectedByDriver,
                events: Some(self.ring_events.load(Ordering::Relaxed)),
                samples: Some(self.ring_samples.load(Ordering::Relaxed)),
            },
            LossCounter::NOT_OBSERVABLE,
        ]
    }
}

/// State shared by the device, the callback and the reader of one stream.
pub(crate) struct StreamShared {
    ring: Ring<Cu8>,
    /// Set by the device (`StopStream`, `Disconnect`, drop): the reader returns `Stopped`.
    stopped: AtomicBool,
    /// Set when the reader is dropped: the callback asks the library to stop.
    reader_gone: AtomicBool,
    /// Set when the callback panicked or received a malformed buffer.
    fault: AtomicBool,
    /// Samples lost since the last queued block (producer only).
    pending_loss: AtomicU64,
    totals: Arc<LossTotals>,
    /// Thread of the reader, woken by the producer.
    reader_thread: OnceLock<Thread>,
    /// Whether the stream thread is still in the library's read loop; set once the thread runs.
    probe: OnceLock<Box<dyn StreamProbe>>,
}

impl StreamShared {
    /// Allocates the ring of a new stream. `None` when the pool cannot be allocated.
    pub(crate) fn new(
        totals: Arc<LossTotals>,
        blocks: usize,
        block_len: usize,
    ) -> Option<Arc<Self>> {
        Some(Arc::new(Self {
            ring: Ring::new(blocks, block_len)?,
            stopped: AtomicBool::new(false),
            reader_gone: AtomicBool::new(false),
            fault: AtomicBool::new(false),
            pending_loss: AtomicU64::new(0),
            totals,
            reader_thread: OnceLock::new(),
            probe: OnceLock::new(),
        }))
    }

    /// Gives the reader the probe of the started stream thread (once).
    pub(crate) fn set_probe(&self, probe: Box<dyn StreamProbe>) {
        let _ = self.probe.set(probe);
    }

    /// Whether the read loop ended on its own; `false` before the probe is set.
    fn loop_ended(&self) -> bool {
        self.probe.get().is_some_and(|p| !p.is_streaming())
    }

    /// Ends the stream for the reader. Called by the device before it stops the library stream.
    pub(crate) fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        self.wake();
    }

    /// Whether the stream ended without a stop of the device: reader dropped or callback fault.
    pub(crate) fn is_running(&self) -> bool {
        !self.stopped.load(Ordering::Acquire)
            && !self.reader_gone.load(Ordering::Acquire)
            && !self.fault.load(Ordering::Acquire)
    }

    pub(crate) fn is_faulted(&self) -> bool {
        self.fault.load(Ordering::Acquire)
    }

    fn wake(&self) {
        if let Some(thread) = self.reader_thread.get() {
            thread.unpark();
        }
    }
}

impl TransferSink for StreamShared {
    fn on_transfer(&self, samples: &[Cu8]) -> bool {
        if !self.is_running() {
            return false;
        }
        let now = Instant::now();
        let mut chunks = samples.chunks(self.ring.block_len());
        while let Some(chunk) = chunks.next() {
            let lost_before = self.pending_loss.load(Ordering::Relaxed);
            if self.ring.push(chunk, lost_before, now) {
                self.pending_loss.store(0, Ordering::Relaxed);
            } else {
                // No free block: this chunk and the rest of the buffer are lost.
                let lost = (chunk.len() + chunks.map(<[Cu8]>::len).sum::<usize>()) as u64;
                self.totals.ring_events.fetch_add(1, Ordering::Relaxed);
                self.totals.ring_samples.fetch_add(lost, Ordering::Relaxed);
                self.pending_loss.fetch_add(lost, Ordering::Relaxed);
                break;
            }
        }
        self.wake();
        true
    }

    fn on_panic(&self) {
        self.fault.store(true, Ordering::Release);
        self.wake();
    }
}

/// The block being read and how far.
struct Current {
    block: SharedBlock<Cu8>,
    offset: usize,
}

/// The reader of one stream (`ReadSamples`), owned by the acquisition context.
pub(crate) struct RtlReader {
    shared: Arc<StreamShared>,
    current: Option<Current>,
    sequence: u64,
}

impl RtlReader {
    pub(crate) fn new(shared: Arc<StreamShared>) -> Self {
        Self {
            shared,
            current: None,
            sequence: 0,
        }
    }

    /// Copies from the current block, or takes the next one; `None` when nothing is queued.
    fn fill(&mut self, out: &mut [Cu8]) -> Option<ReadInfo> {
        let mut lost = 0;
        let mut received_at = None;
        if self
            .current
            .as_ref()
            .is_none_or(|c| c.offset >= c.block.len())
        {
            let queued = self.shared.ring.pop()?;
            lost = queued.lost_before;
            let metadata: BlockMetadata = queued.block.metadata();
            received_at = metadata.monotonic_time;
            self.current = Some(Current {
                block: queued.block,
                offset: 0,
            });
        }
        let current = self.current.as_mut()?;
        let reader = current.block.read();
        let available = &reader.samples()[current.offset..];
        let count = available.len().min(out.len());
        out[..count].copy_from_slice(&available[..count]);
        drop(reader);
        current.offset += count;
        if current.offset >= current.block.len() {
            // Return the block to the pool as soon as it is read.
            self.current = None;
        }
        let info = ReadInfo {
            samples: count,
            sequence: self.sequence,
            discontinuity: lost > 0,
            samples_lost: (lost > 0).then_some(lost),
            received_at,
        };
        self.sequence += 1;
        Some(info)
    }

    /// Why the stream ended, if it did.
    fn ended(&self) -> Option<StreamError> {
        if self.shared.stopped.load(Ordering::Acquire) {
            return Some(StreamError::Stopped);
        }
        if self.shared.fault.load(Ordering::Acquire) {
            return Some(StreamError::Fault);
        }
        None
    }
}

impl StreamReader for RtlReader {
    fn format(&self) -> SampleFormat {
        SampleFormat::Cu8
    }

    fn read(
        &mut self,
        buffer: SampleBuffer<'_>,
        timeout: Duration,
    ) -> Result<ReadInfo, StreamError> {
        let found = buffer.format();
        let SampleBuffer::Cu8(out) = buffer else {
            return Err(StreamError::FormatMismatch {
                expected: SampleFormat::Cu8,
                found,
            });
        };
        if out.is_empty() {
            return Err(StreamError::EmptyBuffer);
        }
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(error) = self.ended() {
                return Err(error);
            }
            if let Some(info) = self.fill(out) {
                return Ok(info);
            }
            if self.shared.loop_ended() && self.ended().is_none() {
                // The read loop ended on its own and nothing is left: the unit was lost.
                return Err(StreamError::Disconnected);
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

impl Drop for RtlReader {
    fn drop(&mut self) {
        // The next callback asks the library to stop; the device finishes the stop.
        self.shared.reader_gone.store(true, Ordering::Release);
    }
}
