// SPDX-License-Identifier: GPL-3.0-or-later

//! The stream lease and the stream counters (`docs/modules/swr-device.md#stream-lease`).
//!
//! A device has at most one stream lease. Its holder reads the stream on its own dedicated thread
//! through [`StreamLease::read`]; the device worker never touches the reader. When the unit is
//! lost the holder's read reports the interruption, and after an automatic reconnection the
//! worker hands a new reader to the same lease: the holder's next read continues the stream and
//! is marked as a discontinuity. Nothing on the read path allocates, logs or takes a lock while a
//! reader is in hand; the lease's lock is taken only to pick up a new reader.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use swr_core::SampleFormat;
use swr_sdr_hal::StreamReader;
use swr_sdr_hal::contract::{ReadInfo, SampleBuffer, StreamError};

use crate::identity::DeviceId;

/// Why a read through the lease returned no samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeaseError {
    /// No sample within the timeout; read again.
    Timeout,
    /// The reader ended (the unit was lost, or the driver failed). The device worker handles it:
    /// the stream resumes on this lease after a reconnection, or the lease ends. Read again to
    /// wait.
    Interrupted(StreamError),
    /// The stream is over for good (stopped, disconnected, lost without reconnection, shutdown).
    Ended,
    /// The buffer was refused (`FormatMismatch`, `EmptyBuffer`); nothing was read.
    Buffer(StreamError),
}

/// What the holder reported about the end of a reader, for the device worker.
const CAUSE_NONE: u8 = 0;
const CAUSE_STOPPED: u8 = 1;
const CAUSE_DISCONNECTED: u8 = 2;
const CAUSE_FAULT: u8 = 3;
const CAUSE_END: u8 = 4;

/// The part of a lease shared by its holder and the device worker.
pub(crate) struct LeaseShared {
    pending: Mutex<Option<Box<dyn StreamReader>>>,
    ready: Condvar,
    has_pending: AtomicBool,
    ended: AtomicBool,
    released: AtomicBool,
    cause: AtomicU8,
    waker: Box<dyn Fn() + Send + Sync>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl LeaseShared {
    /// A lease over `reader`; `waker` wakes the device worker (never blocks).
    pub(crate) fn new(
        reader: Box<dyn StreamReader>,
        waker: Box<dyn Fn() + Send + Sync>,
    ) -> Arc<Self> {
        Arc::new(Self {
            pending: Mutex::new(Some(reader)),
            ready: Condvar::new(),
            has_pending: AtomicBool::new(true),
            ended: AtomicBool::new(false),
            released: AtomicBool::new(false),
            cause: AtomicU8::new(CAUSE_NONE),
            waker,
        })
    }

    /// Hands a new reader to the holder after a reconnection.
    pub(crate) fn resume(&self, reader: Box<dyn StreamReader>) {
        let mut pending = lock(&self.pending);
        *pending = Some(reader);
        self.cause.store(CAUSE_NONE, Ordering::Release);
        self.has_pending.store(true, Ordering::Release);
        self.ready.notify_all();
    }

    /// Ends the lease for good. Set before the stream is stopped, so that the holder sees the end
    /// as final.
    pub(crate) fn end(&self) {
        let mut pending = lock(&self.pending);
        self.ended.store(true, Ordering::Release);
        *pending = None;
        self.has_pending.store(false, Ordering::Release);
        self.ready.notify_all();
    }

    /// Whether the holder dropped the lease.
    pub(crate) fn is_released(&self) -> bool {
        self.released.load(Ordering::Acquire)
    }

    /// The end of the reader reported by the holder, once; `None` when none was reported.
    pub(crate) fn take_cause(&self) -> Option<StreamError> {
        match self.cause.swap(CAUSE_NONE, Ordering::AcqRel) {
            CAUSE_STOPPED => Some(StreamError::Stopped),
            CAUSE_DISCONNECTED => Some(StreamError::Disconnected),
            CAUSE_FAULT => Some(StreamError::Fault),
            CAUSE_END => Some(StreamError::EndOfStream),
            _ => None,
        }
    }

    fn report(&self, error: StreamError) {
        let cause = match error {
            StreamError::Stopped => CAUSE_STOPPED,
            StreamError::Disconnected => CAUSE_DISCONNECTED,
            StreamError::EndOfStream => CAUSE_END,
            _ => CAUSE_FAULT,
        };
        self.cause.store(cause, Ordering::Release);
        (self.waker)();
    }
}

/// The right to read the stream of one device, held by one consumer.
///
/// Dropping the lease stops the stream. `Send`: it moves to the holder's thread.
pub struct StreamLease {
    device: DeviceId,
    shared: Arc<LeaseShared>,
    reader: Option<Box<dyn StreamReader>>,
    resumed: bool,
    taken: u64,
}

impl StreamLease {
    pub(crate) fn new(device: DeviceId, shared: Arc<LeaseShared>) -> Self {
        Self {
            device,
            shared,
            reader: None,
            resumed: false,
            taken: 0,
        }
    }

    /// The device whose stream this is.
    #[must_use]
    pub fn device(&self) -> &DeviceId {
        &self.device
    }

    /// Sample format of the reader in hand, once one was picked up.
    #[must_use]
    pub fn format(&self) -> Option<SampleFormat> {
        self.reader.as_ref().map(|r| r.format())
    }

    /// Sample format of the stream, waiting at most `timeout` for the reader the worker hands
    /// over. `None` when no reader came in time or the lease ended.
    pub fn wait_format(&mut self, timeout: Duration) -> Option<SampleFormat> {
        if self.reader.is_none() {
            self.pick_up(timeout);
        }
        self.format()
    }

    /// Whether the reader in hand runs at the pace of its consumers (an IQ file played as fast as
    /// possible): the holder then waits for room instead of dropping.
    #[must_use]
    pub fn paced_by_consumers(&self) -> bool {
        self.reader.as_ref().is_some_and(|r| r.paced_by_consumers())
    }

    /// Times the stream resumed on this lease after a reconnection.
    #[must_use]
    pub fn resumptions(&self) -> u64 {
        self.taken.saturating_sub(1)
    }

    /// Whether the stream is over for good.
    #[must_use]
    pub fn is_ended(&self) -> bool {
        self.shared.ended.load(Ordering::Acquire)
    }

    /// Reads samples into `buffer`, waiting at most about `timeout`. The first read after a
    /// resumption has `discontinuity` set. Never allocates.
    ///
    /// # Errors
    ///
    /// [`LeaseError`]: `Timeout` and `Interrupted` (read again), `Buffer` (caller error),
    /// `Ended` (final).
    pub fn read(
        &mut self,
        buffer: SampleBuffer<'_>,
        timeout: Duration,
    ) -> Result<ReadInfo, LeaseError> {
        if self.reader.is_none() && !self.pick_up(timeout) {
            return Err(if self.is_ended() {
                LeaseError::Ended
            } else {
                LeaseError::Timeout
            });
        }
        let Some(reader) = self.reader.as_mut() else {
            return Err(LeaseError::Timeout);
        };
        match reader.read(buffer, timeout) {
            Ok(mut info) => {
                if self.resumed {
                    info.discontinuity = true;
                    self.resumed = false;
                }
                Ok(info)
            }
            Err(StreamError::Timeout) => Err(LeaseError::Timeout),
            Err(error) if error.is_recoverable() => Err(LeaseError::Buffer(error)),
            // A finite source is over: final for the holder, not a loss of the device.
            Err(StreamError::EndOfStream) => {
                self.reader = None;
                self.shared.report(StreamError::EndOfStream);
                Err(LeaseError::Ended)
            }
            Err(error) => {
                self.reader = None;
                if self.is_ended() {
                    Err(LeaseError::Ended)
                } else {
                    self.shared.report(error);
                    Err(LeaseError::Interrupted(error))
                }
            }
        }
    }

    /// Takes the reader the worker handed over, waiting at most `timeout` for one.
    fn pick_up(&mut self, timeout: Duration) -> bool {
        if !self.shared.has_pending.load(Ordering::Acquire) && self.is_ended() {
            return false;
        }
        let pending = lock(&self.shared.pending);
        let (mut pending, _) = self
            .shared
            .ready
            .wait_timeout_while(pending, timeout, |p| {
                p.is_none() && !self.shared.ended.load(Ordering::Acquire)
            })
            .unwrap_or_else(PoisonError::into_inner);
        let Some(reader) = pending.take() else {
            return false;
        };
        self.shared.has_pending.store(false, Ordering::Release);
        drop(pending);
        self.reader = Some(reader);
        self.taken += 1;
        self.resumed = self.taken > 1;
        true
    }
}

impl Drop for StreamLease {
    fn drop(&mut self) {
        self.reader = None;
        self.shared.released.store(true, Ordering::Release);
        (self.shared.waker)();
    }
}

impl std::fmt::Debug for StreamLease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamLease")
            .field("device", &self.device)
            .field("resumptions", &self.resumptions())
            .field("ended", &self.is_ended())
            .finish_non_exhaustive()
    }
}

/// Counters of the acquisition stage of one device, since it was connected
/// (`docs/modules/swr-device.md#acquisition`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StreamStats {
    /// Blocks published to the subscribers.
    pub blocks: u64,
    /// Samples read from the device, published or discarded.
    pub samples: u64,
    /// Reads the lease marked as a discontinuity (loss reported by the driver, or a resumption
    /// after a reconnection).
    pub discontinuities: u64,
    /// Samples lost as counted by the driver, when it counts them.
    pub samples_lost: u64,
    /// Times the reader ended unexpectedly (the device was lost).
    pub interruptions: u64,
    /// Changes of the center frequency or of the sample rate while streaming; each marks the
    /// next block as a discontinuity.
    pub retunes: u64,
    /// Blocks read while the block pool was empty: drained from the device and discarded.
    pub exhausted_blocks: u64,
    /// Samples of those blocks, lost to every subscriber.
    pub exhausted_samples: u64,
    /// Gaps found by the timing check: the driver's timestamps show more samples due than were
    /// delivered or reported lost.
    pub timing_gaps: u64,
    /// Samples missing according to the timing check (an estimate).
    pub timing_lost_samples: u64,
    /// Reads that found no sample within the read timeout: the input ran dry (`Buffer
    /// Underruns` of the processing metrics, task 066).
    pub read_timeouts: u64,
    /// Samples per second over the last snapshot interval; `None` before the second snapshot or
    /// when no time elapsed.
    pub throughput: Option<f64>,
}

impl StreamStats {
    /// Every sample known to be lost before any subscriber: reported by the driver, discarded on
    /// an empty pool, or missing by the timing check.
    #[must_use]
    pub fn total_lost(&self) -> u64 {
        self.samples_lost
            .saturating_add(self.exhausted_samples)
            .saturating_add(self.timing_lost_samples)
    }
}

/// Atomic counters written by the acquisition thread and read by the device worker and the
/// callers. Relaxed operations only: each counter is exact, the set is not one snapshot.
#[derive(Debug, Default)]
pub(crate) struct StreamCounters {
    pub(crate) blocks: AtomicU64,
    pub(crate) samples: AtomicU64,
    pub(crate) discontinuities: AtomicU64,
    pub(crate) samples_lost: AtomicU64,
    pub(crate) interruptions: AtomicU64,
    pub(crate) retunes: AtomicU64,
    pub(crate) exhausted_blocks: AtomicU64,
    pub(crate) exhausted_samples: AtomicU64,
    pub(crate) timing_gaps: AtomicU64,
    pub(crate) timing_lost_samples: AtomicU64,
    pub(crate) read_timeouts: AtomicU64,
}

impl StreamCounters {
    pub(crate) fn stats(&self) -> StreamStats {
        let load = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
        StreamStats {
            blocks: load(&self.blocks),
            samples: load(&self.samples),
            discontinuities: load(&self.discontinuities),
            samples_lost: load(&self.samples_lost),
            interruptions: load(&self.interruptions),
            retunes: load(&self.retunes),
            exhausted_blocks: load(&self.exhausted_blocks),
            exhausted_samples: load(&self.exhausted_samples),
            timing_gaps: load(&self.timing_gaps),
            timing_lost_samples: load(&self.timing_lost_samples),
            read_timeouts: load(&self.read_timeouts),
            throughput: None,
        }
    }

    pub(crate) fn add(counter: &AtomicU64, value: u64) {
        counter.fetch_add(value, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use swr_core::{Cf32, Cu8};

    use super::*;

    /// A reader that delivers `blocks` blocks, then ends with `end`.
    struct Script {
        blocks: u64,
        sent: u64,
        end: StreamError,
    }

    impl StreamReader for Script {
        fn format(&self) -> SampleFormat {
            SampleFormat::Cu8
        }

        fn read(
            &mut self,
            buffer: SampleBuffer<'_>,
            _timeout: Duration,
        ) -> Result<ReadInfo, StreamError> {
            if buffer.format() != SampleFormat::Cu8 {
                return Err(StreamError::FormatMismatch {
                    expected: SampleFormat::Cu8,
                    found: buffer.format(),
                });
            }
            if self.sent == self.blocks {
                return Err(self.end);
            }
            self.sent += 1;
            Ok(ReadInfo {
                samples: buffer.len(),
                sequence: self.sent - 1,
                discontinuity: false,
                samples_lost: None,
                received_at: None,
            })
        }
    }

    fn script(blocks: u64, end: StreamError) -> Box<dyn StreamReader> {
        Box::new(Script {
            blocks,
            sent: 0,
            end,
        })
    }

    fn lease(reader: Box<dyn StreamReader>) -> (StreamLease, Arc<LeaseShared>, Arc<AtomicUsize>) {
        let wakes = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&wakes);
        let shared = LeaseShared::new(
            reader,
            Box::new(move || {
                counter.fetch_add(1, Ordering::SeqCst);
            }),
        );
        let id = DeviceId::parse("simulated:sn:SIM-x").unwrap_or_else(|| unreachable!());
        (StreamLease::new(id, Arc::clone(&shared)), shared, wakes)
    }

    const T: Duration = Duration::from_millis(5);

    #[test]
    fn an_interruption_is_reported_and_the_resumed_read_is_a_discontinuity() {
        let (mut lease, shared, wakes) = lease(script(1, StreamError::Disconnected));
        let mut block = [Cu8::default(); 4];
        let first = lease.read(SampleBuffer::from(&mut block[..]), T);
        assert!(matches!(first, Ok(info) if !info.discontinuity));
        assert_eq!(
            lease.read(SampleBuffer::from(&mut block[..]), T),
            Err(LeaseError::Interrupted(StreamError::Disconnected))
        );
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        assert_eq!(shared.take_cause(), Some(StreamError::Disconnected));
        assert_eq!(shared.take_cause(), None);
        assert_eq!(
            lease.read(SampleBuffer::from(&mut block[..]), T),
            Err(LeaseError::Timeout)
        );
        shared.resume(script(2, StreamError::Stopped));
        let resumed = lease.read(SampleBuffer::from(&mut block[..]), T);
        assert!(matches!(resumed, Ok(info) if info.discontinuity));
        let next = lease.read(SampleBuffer::from(&mut block[..]), T);
        assert!(matches!(next, Ok(info) if !info.discontinuity));
        assert_eq!(lease.resumptions(), 1);
    }

    #[test]
    fn an_ended_lease_says_so_and_dropping_it_wakes_the_worker() {
        let (mut lease, shared, wakes) = lease(script(0, StreamError::Stopped));
        shared.end();
        let mut block = [Cu8::default(); 4];
        assert_eq!(
            lease.read(SampleBuffer::from(&mut block[..]), T),
            Err(LeaseError::Ended)
        );
        drop(lease);
        assert!(shared.is_released());
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_format_is_known_once_the_reader_is_picked_up() {
        let (mut lease, shared, _) = lease(script(1, StreamError::Stopped));
        assert_eq!(lease.format(), None);
        assert_eq!(lease.wait_format(T), Some(SampleFormat::Cu8));
        shared.end();
        let (mut ended, shared, _) = lease_ended();
        drop(shared);
        assert_eq!(ended.wait_format(T), None);
    }

    fn lease_ended() -> (StreamLease, Arc<LeaseShared>, Arc<AtomicUsize>) {
        let (lease, shared, wakes) = lease(script(0, StreamError::Stopped));
        shared.end();
        (lease, shared, wakes)
    }

    #[test]
    fn a_wrong_buffer_is_a_caller_error() {
        let (mut lease, _shared, _) = lease(script(1, StreamError::Stopped));
        let mut block = [Cf32::default(); 4];
        assert!(matches!(
            lease.read(SampleBuffer::from(&mut block[..]), T),
            Err(LeaseError::Buffer(StreamError::FormatMismatch { .. }))
        ));
    }
}
