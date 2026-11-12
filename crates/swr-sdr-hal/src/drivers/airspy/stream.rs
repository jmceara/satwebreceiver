// SPDX-License-Identifier: GPL-3.0-or-later

//! The stream path: library callback → bounded ring of pool blocks → `ReadSamples`.
//!
//! The callback (acquisition context, a library thread) takes a block of a pre-allocated
//! `swr_core::BlockPool`, copies the transfer into it and queues it; it never blocks, never
//! allocates and never logs. When no block is free the transfer is dropped and counted
//! (`DetectedByDriver`); the loss the library reports per transfer is counted apart
//! (`ReportedByLibrary`). The queue is a ring of slots as long as the pool: a slot is written only
//! by the producer and taken only by the reader, each slot behind a mutex that the protocol never
//! lets two parties hold at once (the same argument as the block pool's own locks), so taking it is
//! one uncontended atomic operation and needs no `unsafe` code.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use swr_core::{BlockMetadata, BlockPool, Cf32, Cs16, Sample, SampleFormat, SharedBlock};

use crate::contract::{LossCounter, LossOrigin, ReadInfo, SampleBuffer, StreamError, StreamReader};

use super::library::{StreamProbe, Transfer, TransferSamples, TransferSink};

/// Blocks of the ring. With the library's 65 536-sample transfers at 10 MS/s this holds about
/// 0.2 s of samples: 16 × 65 536 × 8 bytes = 8 MiB in `cf32`, half in `cs16`.
pub(crate) const RING_BLOCKS: usize = 16;
/// Samples per block: one unpacked transfer of the library (262 144-byte USB buffers give 65 536
/// complex samples per callback). A larger transfer spans several blocks.
pub(crate) const BLOCK_SAMPLES: usize = 65_536;
/// Longest wait of a read between two checks of the stream state, when no wake-up arrives.
const WAIT_SLICE: Duration = Duration::from_millis(5);
/// Shortest interval between two `airspy_is_streaming` probes of a waiting reader.
const PROBE_INTERVAL: Duration = Duration::from_millis(50);

/// Loss counters of a device since it was opened, one per origin.
#[derive(Debug, Default)]
pub(crate) struct LossTotals {
    library_events: AtomicU64,
    library_samples: AtomicU64,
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
                samples: Some(self.library_samples.load(Ordering::Relaxed)),
            },
            LossCounter {
                origin: LossOrigin::DetectedByDriver,
                events: Some(self.ring_events.load(Ordering::Relaxed)),
                samples: Some(self.ring_samples.load(Ordering::Relaxed)),
            },
        ]
    }
}

/// A queued block and the samples lost just before it.
struct Queued<T: Sample> {
    block: SharedBlock<T>,
    lost_before: u64,
}

/// Bounded single-producer, single-consumer ring of pool blocks.
struct Ring<T: Sample> {
    pool: BlockPool<T>,
    slots: Box<[Mutex<Option<Queued<T>>>]>,
    /// Blocks queued since the start (written by the producer only).
    head: AtomicU64,
    /// Blocks taken since the start (written by the reader only).
    tail: AtomicU64,
}

impl<T: Sample> Ring<T> {
    fn new(blocks: usize, block_len: usize) -> Option<Self> {
        let pool = BlockPool::new(blocks, block_len).ok()?;
        let slots = (0..blocks).map(|_| Mutex::new(None)).collect();
        Some(Self {
            pool,
            slots,
            head: AtomicU64::new(0),
            tail: AtomicU64::new(0),
        })
    }

    fn slot(&self, position: u64) -> &Mutex<Option<Queued<T>>> {
        #[allow(clippy::cast_possible_truncation)] // the remainder is below the slot count
        let index = (position % self.slots.len() as u64) as usize;
        &self.slots[index]
    }

    /// Producer: copies `samples` into one block and queues it. `false` when no block is free.
    ///
    /// A free block means at most `capacity - 1` blocks are queued, so the slot at `head` was
    /// already taken by the reader, which released its lock before it returned that block.
    fn push(&self, samples: &[T], lost_before: u64, received_at: Instant) -> bool {
        let Ok(mut block) = self.pool.try_acquire() else {
            return false;
        };
        {
            let mut writer = block.write();
            if writer.copy_from(samples).is_err() {
                return false;
            }
            let metadata = writer.metadata_mut();
            metadata.discontinuity = lost_before > 0;
            metadata.monotonic_time = Some(received_at);
        }
        let head = self.head.load(Ordering::Relaxed);
        *self
            .slot(head)
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(Queued {
            block: block.freeze(),
            lost_before,
        });
        self.head.store(head + 1, Ordering::Release);
        true
    }

    /// Reader: the oldest queued block, if any.
    fn pop(&self) -> Option<Queued<T>> {
        let tail = self.tail.load(Ordering::Relaxed);
        if tail == self.head.load(Ordering::Acquire) {
            return None;
        }
        let queued = self
            .slot(tail)
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        self.tail.store(tail + 1, Ordering::Release);
        queued
    }

    fn block_len(&self) -> usize {
        self.pool.block_len()
    }
}

enum Rings {
    Cf32(Ring<Cf32>),
    Cs16(Ring<Cs16>),
}

/// State shared by the device, the library callback and the reader of one stream.
pub(crate) struct StreamShared {
    format: SampleFormat,
    rings: Rings,
    /// Set by the device (`StopStream`, `Disconnect`, drop): the reader returns `Stopped`.
    stopped: AtomicBool,
    /// Set when the reader is dropped: the callback asks the library to stop.
    reader_gone: AtomicBool,
    /// Set when the callback panicked.
    fault: AtomicBool,
    /// Samples lost since the last queued block (producer only).
    pending_loss: AtomicU64,
    totals: Arc<LossTotals>,
    /// Thread of the reader, woken by the producer.
    reader_thread: OnceLock<Thread>,
    /// `airspy_is_streaming` for the reader; revoked by the device before it stops or closes.
    probe: RwLock<Option<Box<dyn StreamProbe>>>,
}

impl StreamShared {
    /// Allocates the ring of a new stream. `None` when the pool cannot be allocated.
    pub(crate) fn new(
        format: SampleFormat,
        totals: Arc<LossTotals>,
        probe: Box<dyn StreamProbe>,
        blocks: usize,
        block_len: usize,
    ) -> Option<Arc<Self>> {
        let rings = match format {
            SampleFormat::Cs16 => Rings::Cs16(Ring::new(blocks, block_len)?),
            SampleFormat::Cf32 => Rings::Cf32(Ring::new(blocks, block_len)?),
            SampleFormat::Cu8 => return None,
        };
        Some(Arc::new(Self {
            format,
            rings,
            stopped: AtomicBool::new(false),
            reader_gone: AtomicBool::new(false),
            fault: AtomicBool::new(false),
            pending_loss: AtomicU64::new(0),
            totals,
            reader_thread: OnceLock::new(),
            probe: RwLock::new(Some(probe)),
        }))
    }

    /// Ends the stream for the reader and stops using the probe. Called by the device before it
    /// stops the library stream; waits only for a probe call in progress.
    pub(crate) fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        *self.probe.write().unwrap_or_else(PoisonError::into_inner) = None;
        self.wake();
    }

    /// Whether the stream ended without a stop of the device: reader dropped, callback fault, or
    /// the library no longer streaming (the unit was lost).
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

    /// The library still streams; `None` when the probe was revoked or is in use by the device.
    fn library_streaming(&self) -> Option<bool> {
        let guard = self.probe.try_read().ok()?;
        guard.as_ref().map(|probe| probe.is_streaming())
    }

    /// Producer side of one transfer, split into blocks when it exceeds the block length.
    fn accept<T: Sample>(&self, ring: &Ring<T>, samples: &[T], dropped_by_library: u64) {
        let now = Instant::now();
        if dropped_by_library > 0 {
            self.totals.library_events.fetch_add(1, Ordering::Relaxed);
            self.totals
                .library_samples
                .fetch_add(dropped_by_library, Ordering::Relaxed);
            self.pending_loss
                .fetch_add(dropped_by_library, Ordering::Relaxed);
        }
        let mut chunks = samples.chunks(ring.block_len());
        while let Some(chunk) = chunks.next() {
            let lost_before = self.pending_loss.load(Ordering::Relaxed);
            if ring.push(chunk, lost_before, now) {
                self.pending_loss.store(0, Ordering::Relaxed);
            } else {
                // No free block: this chunk and the rest of the transfer are lost.
                let lost = chunk.len() + chunks.map(<[T]>::len).sum::<usize>();
                let lost = lost as u64;
                self.totals.ring_events.fetch_add(1, Ordering::Relaxed);
                self.totals.ring_samples.fetch_add(lost, Ordering::Relaxed);
                self.pending_loss.fetch_add(lost, Ordering::Relaxed);
                break;
            }
        }
        self.wake();
    }
}

impl TransferSink for StreamShared {
    fn on_transfer(&self, transfer: &Transfer<'_>) -> bool {
        if !self.is_running() {
            return false;
        }
        match (&self.rings, &transfer.samples) {
            (Rings::Cf32(ring), TransferSamples::Cf32(samples)) => {
                self.accept(ring, samples, transfer.dropped_samples);
            }
            (Rings::Cs16(ring), TransferSamples::Cs16(samples)) => {
                self.accept(ring, samples, transfer.dropped_samples);
            }
            // A transfer of another type than requested: the stream is faulted.
            _ => {
                self.fault.store(true, Ordering::Release);
                self.wake();
                return false;
            }
        }
        true
    }

    fn on_panic(&self) {
        self.fault.store(true, Ordering::Release);
        self.wake();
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
}

/// The reader of one stream (`ReadSamples`), owned by the acquisition context.
pub(crate) struct AirspyReader {
    shared: Arc<StreamShared>,
    current: CurrentBlock,
    sequence: u64,
}

impl AirspyReader {
    pub(crate) fn new(shared: Arc<StreamShared>) -> Self {
        Self {
            shared,
            current: CurrentBlock::None,
            sequence: 0,
        }
    }

    /// Copies from the current block, or takes the next one; `None` when nothing is queued.
    fn fill(&mut self, buffer: &mut SampleBuffer<'_>) -> Option<ReadInfo> {
        match (&self.shared.rings, buffer) {
            (Rings::Cf32(ring), SampleBuffer::Cf32(out)) => take(
                ring,
                &mut self.current,
                out,
                &mut self.sequence,
                |c| match c {
                    CurrentBlock::Cf32(c) => Some(c),
                    _ => None,
                },
                CurrentBlock::Cf32,
            ),
            (Rings::Cs16(ring), SampleBuffer::Cs16(out)) => take(
                ring,
                &mut self.current,
                out,
                &mut self.sequence,
                |c| match c {
                    CurrentBlock::Cs16(c) => Some(c),
                    _ => None,
                },
                CurrentBlock::Cs16,
            ),
            _ => None,
        }
    }

    /// Why the stream ended, if it did.
    fn ended(&self) -> Option<StreamError> {
        let shared = &self.shared;
        if shared.stopped.load(Ordering::Acquire) {
            return Some(StreamError::Stopped);
        }
        if shared.fault.load(Ordering::Acquire) {
            return Some(StreamError::Fault);
        }
        None
    }
}

/// Reads from the current block of type `T`, or takes the next queued one.
fn take<T: Sample>(
    ring: &Ring<T>,
    current: &mut CurrentBlock,
    out: &mut [T],
    sequence: &mut u64,
    get: impl Fn(&mut CurrentBlock) -> Option<&mut Current<T>>,
    wrap: impl Fn(Current<T>) -> CurrentBlock,
) -> Option<ReadInfo> {
    let mut lost = 0;
    let mut received_at = None;
    if get(current).is_none_or(|c| c.offset >= c.block.len()) {
        let queued = ring.pop()?;
        lost = queued.lost_before;
        let metadata: BlockMetadata = queued.block.metadata();
        received_at = metadata.monotonic_time;
        *current = wrap(Current {
            block: queued.block,
            offset: 0,
        });
    }
    let block = get(current)?;
    let reader = block.block.read();
    let available = &reader.samples()[block.offset..];
    let count = available.len().min(out.len());
    out[..count].copy_from_slice(&available[..count]);
    drop(reader);
    block.offset += count;
    if block.offset >= block.block.len() {
        // Return the block to the pool as soon as it is read.
        *current = CurrentBlock::None;
    }
    let info = ReadInfo {
        samples: count,
        sequence: *sequence,
        discontinuity: lost > 0,
        samples_lost: (lost > 0).then_some(lost),
        received_at,
    };
    *sequence += 1;
    Some(info)
}

impl StreamReader for AirspyReader {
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
        let mut next_probe = Instant::now();
        loop {
            if let Some(error) = self.ended() {
                return Err(error);
            }
            if let Some(info) = self.fill(&mut buffer) {
                return Ok(info);
            }
            let now = Instant::now();
            if now >= next_probe {
                next_probe = now + PROBE_INTERVAL;
                if self.shared.library_streaming() == Some(false) && self.ended().is_none() {
                    // The library stopped on its own: the unit was lost.
                    return Err(StreamError::Disconnected);
                }
            }
            if now >= deadline {
                return Err(StreamError::Timeout);
            }
            let _ = self.shared.reader_thread.get_or_init(thread::current);
            thread::park_timeout((deadline - now).min(WAIT_SLICE));
        }
    }
}

impl Drop for AirspyReader {
    fn drop(&mut self) {
        // The next callback asks the library to stop; the device finishes the stop.
        self.shared.reader_gone.store(true, Ordering::Release);
    }
}
