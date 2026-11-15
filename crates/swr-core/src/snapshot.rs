// SPDX-License-Identifier: GPL-3.0-or-later

//! A snapshot of complex symbols taken from a processing path on request, for a monitoring view
//! (task 228: the constellation of a demodulator).
//!
//! The writer is a stage of the sample path: [`SymbolSnapshot::offer`] never blocks, never
//! allocates and copies only when a reader asked for a frame ([`SymbolSnapshot::request`]) and
//! the minimum interval has passed since the last copy; otherwise it returns after one atomic
//! load. The reader ([`SymbolSnapshot::take`]) runs on a monitoring thread. The buffer of
//! [`SNAPSHOT_CAPACITY`] points is allocated once, when the snapshot is created
//! (`docs/modules/swr-core.md#symbol-snapshot`).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError, TryLockError};
use std::time::{Duration, Instant};

use crate::Cf32;

/// Most points of one frame.
pub const SNAPSHOT_CAPACITY: usize = 1024;
/// Default shortest interval between two copies.
pub const SNAPSHOT_MIN_INTERVAL: Duration = Duration::from_millis(200);
/// `last_copy` value before the first copy.
const NEVER: u64 = u64::MAX;

struct Frame {
    points: Box<[Cf32]>,
    len: usize,
    /// Written since the reader last took it.
    fresh: bool,
}

/// A frame of at most [`SNAPSHOT_CAPACITY`] complex points shared between one writer on the
/// sample path and readers on monitoring threads.
pub struct SymbolSnapshot {
    requested: AtomicBool,
    origin: Instant,
    /// Nanoseconds since `origin` of the last copy, or [`NEVER`].
    last_copy: AtomicU64,
    min_interval: Duration,
    frame: Mutex<Frame>,
}

impl std::fmt::Debug for SymbolSnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SymbolSnapshot")
            .field("requested", &self.requested.load(Ordering::Relaxed))
            .field("min_interval", &self.min_interval)
            .finish_non_exhaustive()
    }
}

impl SymbolSnapshot {
    /// A snapshot that copies at most once per [`SNAPSHOT_MIN_INTERVAL`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_interval(SNAPSHOT_MIN_INTERVAL)
    }

    /// A snapshot that copies at most once per `min_interval`.
    #[must_use]
    pub fn with_interval(min_interval: Duration) -> Self {
        Self {
            requested: AtomicBool::new(false),
            origin: Instant::now(),
            last_copy: AtomicU64::new(NEVER),
            min_interval,
            frame: Mutex::new(Frame {
                points: vec![Cf32::default(); SNAPSHOT_CAPACITY].into_boxed_slice(),
                len: 0,
                fresh: false,
            }),
        }
    }

    /// Writer side: copies the first [`SNAPSHOT_CAPACITY`] points of `symbols` when a frame was
    /// requested, the minimum interval has passed and the frame is not being read. Never blocks,
    /// never allocates. Returns whether a copy was made.
    pub fn offer(&self, symbols: &[Cf32]) -> bool {
        if symbols.is_empty() || !self.requested.load(Ordering::Acquire) {
            return false;
        }
        #[allow(clippy::cast_possible_truncation)] // ~584 years of uptime
        let now = self.origin.elapsed().as_nanos() as u64;
        let last = self.last_copy.load(Ordering::Relaxed);
        #[allow(clippy::cast_possible_truncation)]
        let interval = self.min_interval.as_nanos() as u64;
        if last != NEVER && now.saturating_sub(last) < interval {
            return false;
        }
        let mut frame = match self.frame.try_lock() {
            Ok(frame) => frame,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return false,
        };
        let n = symbols.len().min(SNAPSHOT_CAPACITY);
        frame.points[..n].copy_from_slice(&symbols[..n]);
        frame.len = n;
        frame.fresh = true;
        drop(frame);
        self.last_copy.store(now, Ordering::Relaxed);
        self.requested.store(false, Ordering::Release);
        true
    }

    /// Reader side: asks the writer for a new frame.
    pub fn request(&self) {
        self.requested.store(true, Ordering::Release);
    }

    /// Whether a frame is requested and not written yet.
    #[must_use]
    pub fn is_requested(&self) -> bool {
        self.requested.load(Ordering::Acquire)
    }

    /// Reader side: replaces the content of `out` with the frame written since the last take and
    /// returns `true`; `false` (and `out` untouched) when there is none.
    pub fn take(&self, out: &mut Vec<Cf32>) -> bool {
        let mut frame = self.frame.lock().unwrap_or_else(PoisonError::into_inner);
        if !frame.fresh {
            return false;
        }
        out.clear();
        out.extend_from_slice(&frame.points[..frame.len]);
        frame.fresh = false;
        true
    }

    /// Forgets the frame and the request (a new run).
    pub fn clear(&self) {
        self.requested.store(false, Ordering::Release);
        self.last_copy.store(NEVER, Ordering::Relaxed);
        let mut frame = self.frame.lock().unwrap_or_else(PoisonError::into_inner);
        frame.len = 0;
        frame.fresh = false;
    }

    /// Holds the frame lock while `f` runs (tests of the non-blocking writer).
    #[doc(hidden)]
    pub fn with_frame_locked<R>(&self, f: impl FnOnce() -> R) -> R {
        let _frame = self.frame.lock().unwrap_or_else(PoisonError::into_inner);
        f()
    }
}

impl Default for SymbolSnapshot {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points(n: usize) -> Vec<Cf32> {
        #[allow(clippy::cast_precision_loss)]
        (0..n).map(|i| Cf32::new(i as f32, -(i as f32))).collect()
    }

    #[test]
    fn nothing_is_copied_without_a_request() {
        let s = SymbolSnapshot::with_interval(Duration::ZERO);
        assert!(!s.offer(&points(10)));
        let mut out = Vec::new();
        assert!(!s.take(&mut out));
        assert_eq!(out.len(), 0);
    }

    #[test]
    fn a_request_copies_at_most_the_capacity_once() {
        let s = SymbolSnapshot::with_interval(Duration::ZERO);
        s.request();
        assert!(s.is_requested());
        assert!(s.offer(&points(SNAPSHOT_CAPACITY + 500)));
        assert!(!s.is_requested());
        // The request was served: the next block is not copied.
        assert!(!s.offer(&points(3)));
        let mut out = Vec::new();
        assert!(s.take(&mut out));
        assert_eq!(out.len(), SNAPSHOT_CAPACITY);
        assert_eq!(out[7], Cf32::new(7.0, -7.0));
        assert!(!s.take(&mut out), "a frame is taken once");
        assert_eq!(
            out.len(),
            SNAPSHOT_CAPACITY,
            "untouched without a new frame"
        );
        s.request();
        assert!(s.offer(&points(5)));
        assert!(s.take(&mut out));
        assert_eq!(out.len(), 5);
        s.request();
        assert!(!s.offer(&[]), "an empty block is no frame");
    }

    #[test]
    fn the_interval_between_copies_is_respected() {
        let s = SymbolSnapshot::with_interval(Duration::from_secs(3600));
        s.request();
        assert!(s.offer(&points(4)), "the first copy is not delayed");
        s.request();
        assert!(!s.offer(&points(4)));
        assert!(s.is_requested(), "the request waits for the interval");
        s.clear();
        s.request();
        assert!(s.offer(&points(4)), "a new run starts without delay");
    }

    #[test]
    fn offer_returns_at_once_while_a_reader_holds_the_frame() {
        let s = SymbolSnapshot::with_interval(Duration::ZERO);
        s.request();
        let start = Instant::now();
        let copied = s.with_frame_locked(|| s.offer(&points(8)));
        assert!(!copied);
        assert!(start.elapsed() < Duration::from_millis(100));
        assert!(s.is_requested(), "the request stays for the next block");
        assert!(s.offer(&points(8)));
    }
}
