// SPDX-License-Identifier: GPL-3.0-or-later

//! The acquisition stage (`docs/modules/swr-device.md#acquisition`, task 056).
//!
//! One dedicated thread per streaming device (role `acquisition`, `swr-acq-<n>`) holds the
//! device's stream lease. It reads each block straight into a block of a pool allocated at stream
//! start, in the native format of the driver (ADR-013), stamps its metadata, checks for sample
//! loss and offers the block to every subscriber through its own bounded queue. It never waits for
//! a subscriber, never allocates, logs or takes a lock shared with another context per block: a
//! full subscriber queue loses for that subscriber only, an empty pool drains the device into a
//! scratch buffer and counts the loss. The device worker logs the losses at a bounded rate from
//! the counters.

mod hub;
mod run;
mod timing;
mod tuning;

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use swr_core::{
    BlockPool, Cf32, Cs16, Cu8, OverflowPolicy, Parameter, PerformanceProfile, PoolStats,
    QueueStats, SampleFormat, StandardState,
};

use crate::stream::{StreamCounters, StreamStats};

pub(crate) use hub::{AttachError, Hub};
pub(crate) use run::{AcquisitionThread, spawn};
pub(crate) use tuning::TuneCell;

/// Default samples per block when no performance profile is given.
pub const DEFAULT_BLOCK_SAMPLES: usize = 65_536;
/// Default number of blocks of the pool when no performance profile is given.
pub const DEFAULT_POOL_BLOCKS: usize = 32;
/// Default read timeout of the acquisition thread: the longest time a stop request waits.
pub const DEFAULT_READ_TIMEOUT: Duration = Duration::from_millis(100);
/// Default limit of simultaneous subscribers of one device.
pub const DEFAULT_MAX_SUBSCRIBERS: usize = 8;
/// Default timing tolerance: a gap shorter than this is not reported by the timing check.
pub const DEFAULT_TIMING_TOLERANCE: Duration = Duration::from_millis(100);
/// Default timing window: the timing reference is renewed after it, so that the drift between
/// the device clock and the system clock never accumulates into a false gap.
pub const DEFAULT_TIMING_WINDOW: Duration = Duration::from_secs(10);
/// Default shortest interval between two loss reports in the log.
pub const DEFAULT_LOSS_LOG_INTERVAL: Duration = Duration::from_secs(10);

/// How the acquisition stage runs. Sizes come from the performance profile
/// ([`AcquisitionSettings::from_profile`]); the rest is fixed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AcquisitionSettings {
    /// Samples per block (`blockSizeSamples`).
    pub block_samples: usize,
    /// Blocks of the pool, allocated at stream start (`poolBlockCount`).
    pub pool_blocks: usize,
    /// Longest wait of one read; a stop request is seen within it.
    pub read_timeout: Duration,
    /// Limit of simultaneous subscribers of one device.
    pub max_subscribers: usize,
    /// Smallest gap the timing check reports (it must exceed the jitter of the driver's
    /// timestamps).
    pub timing_tolerance: Duration,
    /// Interval after which the timing reference is renewed.
    pub timing_window: Duration,
    /// Shortest interval between two loss reports in the log.
    pub loss_log_interval: Duration,
}

impl Default for AcquisitionSettings {
    fn default() -> Self {
        Self {
            block_samples: DEFAULT_BLOCK_SAMPLES,
            pool_blocks: DEFAULT_POOL_BLOCKS,
            read_timeout: DEFAULT_READ_TIMEOUT,
            max_subscribers: DEFAULT_MAX_SUBSCRIBERS,
            timing_tolerance: DEFAULT_TIMING_TOLERANCE,
            timing_window: DEFAULT_TIMING_WINDOW,
            loss_log_interval: DEFAULT_LOSS_LOG_INTERVAL,
        }
    }
}

impl AcquisitionSettings {
    /// The block size and pool block count of the profile; the rest is the default.
    #[must_use]
    pub fn from_profile(profile: &PerformanceProfile) -> Self {
        Self {
            block_samples: profile.count(Parameter::BlockSizeSamples),
            pool_blocks: profile.count(Parameter::PoolBlockCount),
            ..Self::default()
        }
    }

    pub(crate) fn bounded(self) -> Self {
        Self {
            block_samples: self.block_samples.max(1),
            pool_blocks: self.pool_blocks.max(2),
            read_timeout: self.read_timeout.max(Duration::from_millis(1)),
            max_subscribers: self.max_subscribers.max(1),
            timing_window: self.timing_window.max(self.timing_tolerance),
            ..self
        }
    }
}

/// What a subscriber asks for: a name for the status, and its own bounded queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubscriberSpec {
    /// Name shown in the status (`pipeline`, `spectrum`, `recorder`, …).
    pub name: String,
    /// Capacity of its queue, in blocks (`processingQueueCapacity`, `tapQueueCapacity`, …).
    pub capacity: usize,
    /// What its queue does when full: `DropNewest` keeps contiguous runs (processing),
    /// `DropOldest` keeps the newest data (taps). `Reject` behaves as `DropNewest` here: the
    /// acquisition never retries a block.
    pub policy: OverflowPolicy,
}

impl SubscriberSpec {
    /// A subscriber named `name` with a queue of `capacity` blocks and `policy`.
    #[must_use]
    pub fn new(name: impl Into<String>, capacity: usize, policy: OverflowPolicy) -> Self {
        Self {
            name: name.into(),
            capacity,
            policy,
        }
    }
}

/// State of the acquisition stage of a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcquisitionState {
    /// No stream runs.
    Idle,
    /// The stream started; the first block has not arrived yet.
    Starting,
    /// Blocks are arriving.
    Running,
    /// The device was lost; the stream resumes on reconnection.
    Interrupted,
}

impl AcquisitionState {
    /// Stable name (`idle`, `starting`, `running`, `interrupted`).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Interrupted => "interrupted",
        }
    }

    /// The standard state ([`StandardState`]) shown for it.
    #[must_use]
    pub fn standard(self) -> StandardState {
        match self {
            Self::Idle => StandardState::Stopped,
            Self::Starting => StandardState::Initializing,
            Self::Running => StandardState::Running,
            Self::Interrupted => StandardState::Warning(swr_core::StateReason::new(
                crate::lifecycle::RECONNECTING_CODE,
                "The SDR device was lost; acquisition resumes when it is reconnected.",
            )),
        }
    }

    fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Starting,
            2 => Self::Running,
            3 => Self::Interrupted,
            _ => Self::Idle,
        }
    }

    fn to_u8(self) -> u8 {
        match self {
            Self::Idle => 0,
            Self::Starting => 1,
            Self::Running => 2,
            Self::Interrupted => 3,
        }
    }
}

/// One subscriber as the status shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct SubscriberStatus {
    /// Name given at subscription.
    pub name: String,
    /// Counters of its queue: `lost()` is what this subscriber missed.
    pub queue: QueueStats,
}

/// Status of the acquisition stage of a device: the hook of the API and of the processing
/// metrics (task 066).
#[derive(Clone, Debug, PartialEq)]
pub struct AcquisitionStatus {
    /// Current state.
    pub state: AcquisitionState,
    /// Native format of the stream, once known.
    pub format: Option<SampleFormat>,
    /// Counters since the device was connected (throughput from the last snapshot).
    pub stream: StreamStats,
    /// The block pool of the running stream (`exhausted` maps to `Buffer Overrun`).
    pub pool: Option<PoolStats>,
    /// The subscribers attached now.
    pub subscribers: Vec<SubscriberStatus>,
}

/// The pool of the running stream, kept for the status.
#[derive(Clone, Debug)]
pub(crate) enum PoolView {
    Cu8(BlockPool<Cu8>),
    Cs16(BlockPool<Cs16>),
    Cf32(BlockPool<Cf32>),
}

impl PoolView {
    fn stats(&self) -> PoolStats {
        match self {
            Self::Cu8(p) => p.stats(),
            Self::Cs16(p) => p.stats(),
            Self::Cf32(p) => p.stats(),
        }
    }

    fn format(&self) -> SampleFormat {
        match self {
            Self::Cu8(_) => SampleFormat::Cu8,
            Self::Cs16(_) => SampleFormat::Cs16,
            Self::Cf32(_) => SampleFormat::Cf32,
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The part of a device's acquisition shared by its thread, its worker and the callers. Lives as
/// long as the device is owned, across streams and reconnections.
#[derive(Debug)]
pub(crate) struct AcquisitionShared {
    pub(crate) hub: Hub,
    pub(crate) tune: TuneCell,
    pub(crate) counters: StreamCounters,
    state: AtomicU8,
    /// Set by the thread when its pool is allocated (stream start), cleared at stream end. Never
    /// taken per block.
    pool: Mutex<Option<PoolView>>,
}

impl AcquisitionShared {
    pub(crate) fn new(max_subscribers: usize) -> Arc<Self> {
        Arc::new(Self {
            hub: Hub::new(max_subscribers),
            tune: TuneCell::default(),
            counters: StreamCounters::default(),
            state: AtomicU8::new(AcquisitionState::Idle.to_u8()),
            pool: Mutex::new(None),
        })
    }

    pub(crate) fn state(&self) -> AcquisitionState {
        AcquisitionState::from_u8(self.state.load(Ordering::Acquire))
    }

    pub(crate) fn set_state(&self, state: AcquisitionState) {
        self.state.store(state.to_u8(), Ordering::Release);
    }

    pub(crate) fn set_pool(&self, pool: Option<PoolView>) {
        *lock(&self.pool) = pool;
    }

    /// The status, with `stream` as the counters to show (the worker adds the throughput).
    pub(crate) fn status(&self, stream: StreamStats) -> AcquisitionStatus {
        let pool = lock(&self.pool).clone();
        AcquisitionStatus {
            state: self.state(),
            format: pool.as_ref().map(PoolView::format),
            stream,
            pool: pool.as_ref().map(PoolView::stats),
            subscribers: self.hub.subscribers(),
        }
    }
}

/// Test hook of the zero-allocation test: called by the acquisition thread after each published
/// block with the count of blocks it published. Only with the `test-support` feature, never in
/// the binary.
#[cfg(feature = "test-support")]
static PUBLISHED_HOOK: std::sync::OnceLock<fn(u64)> = std::sync::OnceLock::new();

/// Installs the test hook (once per process).
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub fn set_published_hook(hook: fn(u64)) {
    let _ = PUBLISHED_HOOK.set(hook);
}

#[cfg(feature = "test-support")]
fn published_hook(blocks: u64) {
    if let Some(hook) = PUBLISHED_HOOK.get() {
        hook(blocks);
    }
}

#[cfg(not(feature = "test-support"))]
fn published_hook(_blocks: u64) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_kept_inside_their_limits() {
        let settings = AcquisitionSettings {
            block_samples: 0,
            pool_blocks: 0,
            read_timeout: Duration::ZERO,
            max_subscribers: 0,
            timing_tolerance: Duration::from_secs(1),
            timing_window: Duration::ZERO,
            loss_log_interval: Duration::ZERO,
        }
        .bounded();
        assert_eq!(settings.block_samples, 1);
        assert_eq!(settings.pool_blocks, 2);
        assert_eq!(settings.max_subscribers, 1);
        assert!(settings.read_timeout > Duration::ZERO);
        assert_eq!(settings.timing_window, Duration::from_secs(1));
    }

    #[test]
    fn states_round_trip_and_map_to_standard_states() {
        for state in [
            AcquisitionState::Idle,
            AcquisitionState::Starting,
            AcquisitionState::Running,
            AcquisitionState::Interrupted,
        ] {
            assert_eq!(AcquisitionState::from_u8(state.to_u8()), state);
        }
        assert_eq!(AcquisitionState::Running.standard(), StandardState::Running);
        assert!(matches!(
            AcquisitionState::Interrupted.standard(),
            StandardState::Warning(_)
        ));
        assert_eq!(AcquisitionState::Idle.as_str(), "idle");
    }
}
