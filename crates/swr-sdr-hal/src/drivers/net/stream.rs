// SPDX-License-Identifier: GPL-3.0-or-later

//! The sample path of a network source: socket bytes → pool blocks of the bounded ring →
//! `ReadSamples`.
//!
//! A [`StreamSlot`] belongs to one connection. Each `StartStream` puts a new [`NetStream`] (its
//! ring) in the slot and hands its [`NetReader`]; `StopStream` takes it out. The [`SampleSink`],
//! on the reader thread, notices a change by an atomic generation and only then takes the slot's
//! lock (once per start or stop, never per block). With no stream in the slot the bytes are
//! drained and discarded, the sample alignment kept. A full ring drops the bytes and counts them
//! (`DetectedByDriver`); the next block carries the discontinuity.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use swr_core::{Cf32, Cs16, Cu8, Sample, SampleFormat, SharedBlock};

use crate::contract::{LossCounter, LossOrigin, ReadInfo, SampleBuffer, StreamError, StreamReader};
use crate::drivers::ring::Ring;
use crate::error::SdrHalError;

use super::NetLoss;
use super::link::StreamSink;

/// Longest wait of a read between two checks of the stream state, when no wake-up arrives.
const WAIT_SLICE: Duration = Duration::from_millis(5);
/// Longest encoding of a sample on the wire (`Cf32`).
const MAX_SAMPLE_BYTES: usize = 8;

/// A sample type as it travels on the wire: its size and its decoding.
pub trait WireSample: Sample {
    /// Bytes of one sample.
    const BYTES: usize;

    /// Decodes one sample from exactly [`WireSample::BYTES`] bytes.
    fn decode(bytes: &[u8]) -> Self;

    /// The slice of a caller's buffer when it holds this type.
    fn slice(buffer: SampleBuffer<'_>) -> Option<&mut [Self]>;
}

impl WireSample for Cu8 {
    const BYTES: usize = 2;

    fn decode(bytes: &[u8]) -> Self {
        Self {
            i: bytes[0],
            q: bytes[1],
        }
    }

    fn slice(buffer: SampleBuffer<'_>) -> Option<&mut [Self]> {
        match buffer {
            SampleBuffer::Cu8(out) => Some(out),
            _ => None,
        }
    }
}

/// Little-endian 16-bit components (`SpyServer` `int16`).
impl WireSample for Cs16 {
    const BYTES: usize = 4;

    fn decode(bytes: &[u8]) -> Self {
        Self {
            i: i16::from_le_bytes([bytes[0], bytes[1]]),
            q: i16::from_le_bytes([bytes[2], bytes[3]]),
        }
    }

    fn slice(buffer: SampleBuffer<'_>) -> Option<&mut [Self]> {
        match buffer {
            SampleBuffer::Cs16(out) => Some(out),
            _ => None,
        }
    }
}

/// Little-endian IEEE 754 components (`SpyServer` `float`).
impl WireSample for Cf32 {
    const BYTES: usize = 8;

    fn decode(bytes: &[u8]) -> Self {
        Self {
            re: f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            im: f32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
        }
    }

    fn slice(buffer: SampleBuffer<'_>) -> Option<&mut [Self]> {
        match buffer {
            SampleBuffer::Cf32(out) => Some(out),
            _ => None,
        }
    }
}

const RUNNING: u8 = 0;
const STOPPED: u8 = 1;
const LOST: u8 = 2;

/// One stream: its ring and its state, shared by the sink and the reader.
struct NetStream<T: Sample> {
    ring: Ring<T>,
    state: AtomicU8,
    /// Samples lost since the last queued block (producer only).
    pending_loss: AtomicU64,
    /// The next queued block starts a discontinuity without a known loss (producer only).
    pending_break: AtomicBool,
    /// Thread of the reader, woken by the producer.
    reader_thread: OnceLock<Thread>,
}

impl<T: Sample> NetStream<T> {
    fn is_running(&self) -> bool {
        self.state.load(Ordering::Acquire) == RUNNING
    }

    /// Ends the stream once; a later end does not change the first.
    fn end(&self, state: u8) {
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
}

/// The streams of one connection, one at a time, and the connection's loss counter.
pub struct StreamSlot<T: Sample> {
    blocks: usize,
    block_len: usize,
    /// Incremented at each start and stop: the sink refreshes its stream when it changes.
    generation: AtomicU64,
    current: Mutex<Option<Arc<NetStream<T>>>>,
    /// The loss that ended the connection (`NetLoss` as `u8`), 0 while connected.
    ended: AtomicU8,
    /// Set when the connection was closed by the station.
    closed: AtomicBool,
    loss_events: AtomicU64,
    loss_samples: AtomicU64,
}

impl<T: WireSample> StreamSlot<T> {
    /// The slot of a connection whose streams use a ring of `blocks` blocks of `block_len`
    /// samples (both at least 1).
    #[must_use]
    pub fn new(blocks: usize, block_len: usize) -> Arc<Self> {
        Arc::new(Self {
            blocks: blocks.max(1),
            block_len: block_len.max(1),
            generation: AtomicU64::new(0),
            current: Mutex::new(None),
            ended: AtomicU8::new(0),
            closed: AtomicBool::new(false),
            loss_events: AtomicU64::new(0),
            loss_samples: AtomicU64::new(0),
        })
    }

    /// The sink to hand to `Link::start`.
    #[must_use]
    pub fn sink(self: &Arc<Self>) -> SampleSink<T> {
        SampleSink {
            slot: Arc::clone(self),
            seen: u64::MAX,
            current: None,
            carry: [0; MAX_SAMPLE_BYTES],
            carry_len: 0,
        }
    }

    /// Starts a stream (allocates its ring) and returns its reader; a running stream is stopped.
    ///
    /// # Errors
    ///
    /// The error of the loss when the connection already ended (`Disconnected` when closed by the
    /// station); `LibraryError` (`ring_allocation`) when the pool cannot be allocated.
    pub fn start(&self) -> Result<NetReader<T>, SdrHalError> {
        if let Some(error) = self.connection_error() {
            return Err(error);
        }
        let ring = Ring::new(self.blocks, self.block_len).ok_or(SdrHalError::LibraryError {
            operation: crate::contract::Operation::StartStream,
            code: "ring_allocation",
            context: String::from("the block pool of the network stream cannot be allocated"),
        })?;
        let stream = Arc::new(NetStream {
            ring,
            state: AtomicU8::new(RUNNING),
            pending_loss: AtomicU64::new(0),
            pending_break: AtomicBool::new(false),
            reader_thread: OnceLock::new(),
        });
        let previous = self.lock().replace(Arc::clone(&stream));
        self.generation.fetch_add(1, Ordering::Release);
        if let Some(previous) = previous {
            previous.end(STOPPED);
        }
        // The connection may have ended between the check and the swap.
        if self.ended.load(Ordering::Acquire) != 0 || self.closed.load(Ordering::Acquire) {
            stream.end(LOST);
        }
        Ok(NetReader {
            stream,
            current: None,
            sequence: 0,
        })
    }

    /// Stops the running stream, if any: its reader returns `Stopped`.
    pub fn stop(&self) {
        let previous = self.lock().take();
        self.generation.fetch_add(1, Ordering::Release);
        if let Some(previous) = previous {
            previous.end(STOPPED);
        }
    }

    /// Whether a stream runs.
    #[must_use]
    pub fn is_streaming(&self) -> bool {
        self.lock().as_ref().is_some_and(|s| s.is_running())
    }

    /// The loss counter of the connection (`DetectedByDriver`: ring full).
    #[must_use]
    pub fn loss_counter(&self) -> LossCounter {
        LossCounter {
            origin: LossOrigin::DetectedByDriver,
            events: Some(self.loss_events.load(Ordering::Relaxed)),
            samples: Some(self.loss_samples.load(Ordering::Relaxed)),
        }
    }

    /// The error of a connection that ended, `None` while it is up.
    fn connection_error(&self) -> Option<SdrHalError> {
        if let Some(loss) = NetLoss::from_u8(self.ended.load(Ordering::Acquire)) {
            return Some(loss.error());
        }
        self.closed
            .load(Ordering::Acquire)
            .then_some(SdrHalError::Disconnected)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Arc<NetStream<T>>>> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The connection ended: the running stream ends with it (its reader drains, then returns
    /// `Disconnected`).
    fn end(&self, loss: Option<NetLoss>) {
        match loss {
            Some(loss) => self.ended.store(loss as u8, Ordering::Release),
            None => self.closed.store(true, Ordering::Release),
        }
        if let Some(stream) = self.lock().as_ref() {
            stream.end(LOST);
        }
    }
}

/// The producer side of a [`StreamSlot`], run on the reader thread of the connection. A protocol
/// with framing (`SpyServer`) calls [`SampleSink::push_bytes`] with each payload; a raw stream
/// (`rtl_tcp`) hands the sink itself to `Link::start`.
pub struct SampleSink<T: Sample> {
    slot: Arc<StreamSlot<T>>,
    /// Generation of the slot when `current` was taken.
    seen: u64,
    current: Option<Arc<NetStream<T>>>,
    /// Bytes of a sample split across two reads.
    carry: [u8; MAX_SAMPLE_BYTES],
    carry_len: usize,
}

impl<T: WireSample> SampleSink<T> {
    /// Decodes `bytes` (continuing a split sample) into blocks of the running stream; with no
    /// stream they are discarded. Never blocks and never allocates.
    pub fn push_bytes(&mut self, mut bytes: &[u8], received_at: Instant) {
        let Some(stream) = self.running() else {
            self.skip(bytes);
            return;
        };
        let mut queued = false;
        loop {
            let available = (self.carry_len + bytes.len()) / T::BYTES;
            if available == 0 {
                break;
            }
            let lost_before = stream.pending_loss.load(Ordering::Relaxed);
            let discontinuity = stream.pending_break.load(Ordering::Relaxed);
            let pushed = stream
                .ring
                .push_with(lost_before, discontinuity, received_at, |out| {
                    self.decode_into(&mut bytes, out)
                });
            if pushed {
                stream.pending_loss.store(0, Ordering::Relaxed);
                stream.pending_break.store(false, Ordering::Relaxed);
                queued = true;
            } else {
                // No free block: every whole sample left is lost.
                let lost = available as u64;
                self.slot.loss_events.fetch_add(1, Ordering::Relaxed);
                self.slot.loss_samples.fetch_add(lost, Ordering::Relaxed);
                stream.pending_loss.fetch_add(lost, Ordering::Relaxed);
                self.skip(bytes);
                bytes = &[];
                break;
            }
        }
        self.keep(bytes);
        if queued {
            stream.wake();
        }
    }

    /// Writes up to `out.len()` whole samples, completing the carried one first; consumes their
    /// bytes. Returns the count.
    fn decode_into(&mut self, bytes: &mut &[u8], out: &mut [T]) -> usize {
        let mut written = 0;
        if self.carry_len > 0 {
            if out.is_empty() {
                return 0;
            }
            let need = T::BYTES - self.carry_len;
            if bytes.len() < need {
                return 0;
            }
            self.carry[self.carry_len..T::BYTES].copy_from_slice(&bytes[..need]);
            out[0] = T::decode(&self.carry[..T::BYTES]);
            self.carry_len = 0;
            *bytes = &bytes[need..];
            written = 1;
        }
        let whole = (bytes.len() / T::BYTES).min(out.len() - written);
        for (sample, chunk) in out[written..written + whole]
            .iter_mut()
            .zip(bytes.chunks_exact(T::BYTES))
        {
            *sample = T::decode(chunk);
        }
        *bytes = &bytes[whole * T::BYTES..];
        written + whole
    }

    /// The running stream, if any; the slot's lock is taken only after a start or a stop.
    fn running(&mut self) -> Option<Arc<NetStream<T>>> {
        let generation = self.slot.generation.load(Ordering::Acquire);
        if generation != self.seen {
            self.current.clone_from(&self.slot.lock());
            self.seen = generation;
        }
        self.current
            .as_ref()
            .filter(|stream| stream.is_running())
            .map(Arc::clone)
    }

    /// `samples` were lost before the next bytes, upstream of the station (a gap the protocol
    /// detected): the next block of the running stream carries the discontinuity and the count.
    /// Nothing without a running stream. Never blocks and never allocates.
    pub fn note_loss(&mut self, samples: u64) {
        if let Some(stream) = self.running() {
            stream.pending_loss.fetch_add(samples, Ordering::Relaxed);
            stream.pending_break.store(true, Ordering::Relaxed);
        }
    }

    /// The next bytes do not continue the previous ones (the server changed its frequency or
    /// rate): the next block of the running stream is a discontinuity, with no loss counted.
    pub fn note_discontinuity(&mut self) {
        if let Some(stream) = self.running() {
            stream.pending_break.store(true, Ordering::Relaxed);
        }
    }

    /// Discards `bytes`, keeping the sample alignment.
    fn skip(&mut self, bytes: &[u8]) {
        let total = self.carry_len + bytes.len();
        let rest = total % T::BYTES;
        if rest <= bytes.len() {
            self.carry[..rest].copy_from_slice(&bytes[bytes.len() - rest..]);
        } else {
            // Fewer new bytes than the remainder: the carry keeps its bytes and takes them all.
            self.carry[self.carry_len..rest].copy_from_slice(bytes);
        }
        self.carry_len = rest;
    }

    /// Keeps the bytes of a split sample (fewer than one sample once decoding stops).
    fn keep(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.carry[self.carry_len..self.carry_len + bytes.len()].copy_from_slice(bytes);
        self.carry_len += bytes.len();
    }

    /// The connection ended (`None`: closed by the station).
    pub fn end(&mut self, loss: Option<NetLoss>) {
        self.slot.end(loss);
    }
}

impl<T: WireSample> StreamSink for SampleSink<T> {
    fn on_bytes(&mut self, bytes: &[u8], received_at: Instant) -> Result<(), NetLoss> {
        self.push_bytes(bytes, received_at);
        Ok(())
    }

    fn on_end(&mut self, loss: Option<NetLoss>) {
        self.end(loss);
    }
}

/// The block being read and how far.
struct Current<T: Sample> {
    block: SharedBlock<T>,
    offset: usize,
}

/// The reader of one network stream (`ReadSamples`), owned by the acquisition context. Queued
/// blocks are delivered before the end of the connection is reported as `Disconnected`.
pub struct NetReader<T: Sample> {
    stream: Arc<NetStream<T>>,
    current: Option<Current<T>>,
    sequence: u64,
}

impl<T: WireSample> NetReader<T> {
    fn fill(&mut self, out: &mut [T]) -> Option<ReadInfo> {
        let mut lost = 0;
        let mut discontinuity = false;
        let mut received_at = None;
        if self
            .current
            .as_ref()
            .is_none_or(|c| c.offset >= c.block.len())
        {
            let queued = self.stream.ring.pop()?;
            lost = queued.lost_before;
            discontinuity = queued.block.metadata().discontinuity;
            received_at = queued.block.metadata().monotonic_time;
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
            self.current = None;
        }
        let info = ReadInfo {
            samples: count,
            sequence: self.sequence,
            discontinuity: discontinuity || lost > 0,
            samples_lost: (lost > 0).then_some(lost),
            received_at,
        };
        self.sequence += 1;
        Some(info)
    }
}

impl<T: WireSample> StreamReader for NetReader<T> {
    fn format(&self) -> SampleFormat {
        T::FORMAT
    }

    fn read(
        &mut self,
        buffer: SampleBuffer<'_>,
        timeout: Duration,
    ) -> Result<ReadInfo, StreamError> {
        let found = buffer.format();
        let Some(out) = T::slice(buffer) else {
            return Err(StreamError::FormatMismatch {
                expected: T::FORMAT,
                found,
            });
        };
        if out.is_empty() {
            return Err(StreamError::EmptyBuffer);
        }
        let deadline = Instant::now() + timeout;
        loop {
            let state = self.stream.state.load(Ordering::Acquire);
            if state == STOPPED {
                return Err(StreamError::Stopped);
            }
            if let Some(info) = self.fill(out) {
                return Ok(info);
            }
            if state == LOST {
                return Err(StreamError::Disconnected);
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(StreamError::Timeout);
            }
            let _ = self.stream.reader_thread.get_or_init(thread::current);
            thread::park_timeout((deadline - now).min(WAIT_SLICE));
        }
    }
}

impl<T: Sample> Drop for NetReader<T> {
    fn drop(&mut self) {
        // Dropping the reader stops its stream: the sink discards from now on.
        self.stream.end(STOPPED);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_all(reader: &mut NetReader<Cu8>, out: &mut [Cu8]) -> Vec<Cu8> {
        let mut got = Vec::new();
        while let Ok(info) = reader.read(SampleBuffer::from(&mut *out), Duration::ZERO) {
            got.extend_from_slice(&out[..info.samples]);
        }
        got
    }

    #[test]
    fn samples_split_across_reads_keep_their_alignment() {
        let slot = StreamSlot::<Cs16>::new(8, 4);
        let mut sink = slot.sink();
        let mut reader = slot.start().unwrap();
        let bytes: Vec<u8> = [1i16, -2, 3, -4, 5, -6]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let now = Instant::now();
        // 12 bytes in pieces of 3, 1, 5 and 3.
        sink.push_bytes(&bytes[..3], now);
        sink.push_bytes(&bytes[3..4], now);
        sink.push_bytes(&bytes[4..9], now);
        sink.push_bytes(&bytes[9..], now);
        let mut out = [Cs16::default(); 8];
        let mut got = Vec::new();
        while let Ok(info) = reader.read(SampleBuffer::from(&mut out[..]), Duration::ZERO) {
            got.extend_from_slice(&out[..info.samples]);
        }
        assert_eq!(
            got,
            [
                Cs16 { i: 1, q: -2 },
                Cs16 { i: 3, q: -4 },
                Cs16 { i: 5, q: -6 }
            ]
        );
    }

    #[test]
    fn bytes_without_a_stream_are_discarded_aligned() {
        let slot = StreamSlot::<Cu8>::new(4, 8);
        let mut sink = slot.sink();
        let now = Instant::now();
        sink.push_bytes(&[9, 9, 9], now); // one sample and a half, discarded
        let mut reader = slot.start().unwrap();
        sink.push_bytes(&[9, 1, 2], now); // completes the kept half, then one sample
        let mut out = [Cu8::default(); 8];
        assert_eq!(
            read_all(&mut reader, &mut out),
            [Cu8 { i: 9, q: 9 }, Cu8 { i: 1, q: 2 }]
        );
    }

    #[test]
    fn a_full_ring_drops_counts_and_marks_the_next_block() {
        let slot = StreamSlot::<Cu8>::new(2, 2);
        let mut sink = slot.sink();
        let mut reader = slot.start().unwrap();
        let now = Instant::now();
        sink.push_bytes(&[1, 1, 2, 2, 3, 3, 4, 4], now); // two blocks of two samples
        sink.push_bytes(&[5, 5, 6, 6, 7], now); // ring full: two samples lost, half kept
        let counter = slot.loss_counter();
        assert_eq!((counter.events, counter.samples), (Some(1), Some(2)));
        let mut out = [Cu8::default(); 8];
        assert_eq!(read_all(&mut reader, &mut out).len(), 4);
        sink.push_bytes(&[7, 8, 8], now);
        let info = reader
            .read(SampleBuffer::from(&mut out[..]), Duration::ZERO)
            .unwrap();
        assert!(info.discontinuity);
        assert_eq!(info.samples_lost, Some(2));
        assert_eq!(&out[..2], [Cu8 { i: 7, q: 7 }, Cu8 { i: 8, q: 8 }]);
    }

    #[test]
    fn stop_drop_and_loss_end_the_reader() {
        let slot = StreamSlot::<Cu8>::new(2, 4);
        let mut sink = slot.sink();
        let mut out = [Cu8::default(); 4];
        let mut first = slot.start().unwrap();
        assert!(slot.is_streaming());
        slot.stop();
        assert!(!slot.is_streaming());
        assert_eq!(
            first.read(SampleBuffer::from(&mut out[..]), Duration::ZERO),
            Err(StreamError::Stopped)
        );
        let mut second = slot.start().unwrap();
        assert_eq!(
            second.read(SampleBuffer::from(&mut out[..]), Duration::ZERO),
            Err(StreamError::Timeout)
        );
        let mut wrong = [Cs16::default(); 2];
        assert!(matches!(
            second.read(SampleBuffer::from(&mut wrong[..]), Duration::ZERO),
            Err(StreamError::FormatMismatch { .. })
        ));
        sink.push_bytes(&[1, 2], Instant::now());
        sink.end(Some(NetLoss::Silent));
        // The queued sample first, then the loss.
        assert!(
            second
                .read(SampleBuffer::from(&mut out[..]), Duration::ZERO)
                .is_ok()
        );
        assert_eq!(
            second.read(SampleBuffer::from(&mut out[..]), Duration::ZERO),
            Err(StreamError::Disconnected)
        );
        assert_eq!(slot.start().err(), Some(SdrHalError::StreamSilent));
        drop(second);

        let closed = StreamSlot::<Cu8>::new(2, 4);
        let reader = closed.start().unwrap();
        drop(reader);
        assert!(
            !closed.is_streaming(),
            "dropping the reader stops the stream"
        );
        closed.sink().end(None);
        assert_eq!(closed.start().err(), Some(SdrHalError::Disconnected));
    }

    #[test]
    fn wire_formats_decode_little_endian() {
        assert_eq!(Cu8::decode(&[3, 250]), Cu8 { i: 3, q: 250 });
        assert_eq!(
            Cs16::decode(&[0x01, 0x80, 0xff, 0x7f]),
            Cs16 {
                i: i16::MIN + 1,
                q: i16::MAX
            }
        );
        let mut bytes = [0; 8];
        bytes[..4].copy_from_slice(&0.5f32.to_le_bytes());
        bytes[4..].copy_from_slice(&(-1.0f32).to_le_bytes());
        assert_eq!(Cf32::decode(&bytes), Cf32 { re: 0.5, im: -1.0 });
    }
}
