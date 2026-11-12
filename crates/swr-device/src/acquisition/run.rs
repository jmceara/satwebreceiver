// SPDX-License-Identifier: GPL-3.0-or-later

//! The acquisition thread: reads the stream lease into pool blocks, stamps their metadata, checks
//! for loss and publishes them. Every allocation happens when the stream starts (the pool and the
//! scratch buffer) or when its format changes after a reconnection; the per-block path only reads,
//! copies metadata, updates atomic counters and pushes into bounded queues.

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use swr_core::{
    BlockMetadata, BlockPool, Cf32, Cs16, Cu8, IqBlock, Sample, SampleFormat, SharedBlock,
    SpawnError, StopToken, ThreadHandle, ThreadManager, ThreadRole, ThreadSpec,
};
use swr_sdr_hal::contract::{ReadInfo, SampleBuffer, StreamError};

use super::hub::Outputs;
use super::timing::TimingCheck;
use super::{AcquisitionSettings, AcquisitionShared, AcquisitionState, PoolView, published_hook};
use crate::stream::{LeaseError, StreamCounters, StreamLease};

/// Sleep of a source paced by its consumers while they have no room.
const PACED_WAIT: Duration = Duration::from_millis(1);

/// The wall-clock reference is taken again after this interval, so that a correction of the
/// system clock reaches the block timestamps.
const WALL_REFERENCE_INTERVAL: Duration = Duration::from_secs(60);

/// A running acquisition thread.
#[derive(Debug)]
pub(crate) struct AcquisitionThread {
    handle: ThreadHandle,
}

impl AcquisitionThread {
    /// Asks the thread to stop (seen within one read timeout).
    pub(crate) fn stop(&self) {
        self.handle.stop();
    }

    /// Waits at most `timeout` for the thread to end; `false` when it did not.
    pub(crate) fn join(&self, timeout: Duration) -> bool {
        self.handle.join_timeout(timeout).is_some()
    }
}

/// Starts the acquisition thread of a device over `lease`.
pub(crate) fn spawn(
    threads: &ThreadManager,
    name: String,
    lease: StreamLease,
    shared: &Arc<AcquisitionShared>,
    settings: AcquisitionSettings,
) -> Result<AcquisitionThread, SpawnError> {
    shared.set_state(AcquisitionState::Starting);
    let mut lease = Some(lease);
    let body_shared = Arc::clone(shared);
    let spawned = threads.spawn(
        ThreadSpec::new(name, ThreadRole::Acquisition),
        move |stop: &StopToken| {
            // Never restarted (`RestartPolicy::Never`): the lease is used once.
            if let Some(mut lease) = lease.take() {
                run(&mut lease, &body_shared, &settings, stop);
            }
            Ok(())
        },
    );
    match spawned {
        Ok(handle) => Ok(AcquisitionThread { handle }),
        Err(error) => {
            shared.set_state(AcquisitionState::Idle);
            Err(error)
        }
    }
}

/// The buffers of one stream format: the pool and the scratch buffer the device is drained into
/// when the pool is empty.
enum Buffers {
    Cu8(BlockPool<Cu8>, Vec<Cu8>),
    Cs16(BlockPool<Cs16>, Vec<Cs16>),
    Cf32(BlockPool<Cf32>, Vec<Cf32>),
}

impl Buffers {
    fn new(format: SampleFormat, settings: &AcquisitionSettings) -> Option<(Self, PoolView)> {
        let blocks = settings.pool_blocks;
        let len = settings.block_samples;
        Some(match format {
            SampleFormat::Cu8 => {
                let pool = BlockPool::new(blocks, len).ok()?;
                (
                    Self::Cu8(pool.clone(), vec![Cu8::default(); len]),
                    PoolView::Cu8(pool),
                )
            }
            SampleFormat::Cs16 => {
                let pool = BlockPool::new(blocks, len).ok()?;
                (
                    Self::Cs16(pool.clone(), vec![Cs16::default(); len]),
                    PoolView::Cs16(pool),
                )
            }
            SampleFormat::Cf32 => {
                let pool = BlockPool::new(blocks, len).ok()?;
                (
                    Self::Cf32(pool.clone(), vec![Cf32::default(); len]),
                    PoolView::Cf32(pool),
                )
            }
        })
    }
}

/// What the loop does after one read.
enum Flow {
    Format(SampleFormat),
    End,
}

/// Per-stream state of the loop: plain data.
struct Stamp {
    /// Sequence number of the next block, counting the discarded ones.
    sequence: u64,
    /// A loss happened since the last published block (discarded block, interruption).
    pending_gap: bool,
    /// Generation of the tuning last seen.
    generation: Option<u64>,
    timing: TimingCheck,
    /// Monotonic and wall-clock times taken together.
    wall_reference: (Instant, SystemTime),
}

impl Stamp {
    fn new(settings: &AcquisitionSettings) -> Self {
        Self {
            sequence: 0,
            pending_gap: false,
            generation: None,
            timing: TimingCheck::new(settings.timing_tolerance, settings.timing_window),
            wall_reference: (Instant::now(), SystemTime::now()),
        }
    }

    fn interrupted(&mut self) {
        self.pending_gap = true;
        self.timing.reset();
    }

    fn wall_time(&mut self, at: Instant, now: Instant) -> SystemTime {
        if now.saturating_duration_since(self.wall_reference.0) >= WALL_REFERENCE_INTERVAL {
            self.wall_reference = (now, SystemTime::now());
        }
        let (mono, wall) = self.wall_reference;
        match at.checked_duration_since(mono) {
            Some(after) => wall.checked_add(after).unwrap_or(wall),
            None => wall
                .checked_sub(mono.saturating_duration_since(at))
                .unwrap_or(wall),
        }
    }

    /// Accounts one read and returns the metadata of its block.
    fn account(
        &mut self,
        info: &ReadInfo,
        shared: &AcquisitionShared,
        now: Instant,
    ) -> BlockMetadata {
        let counters = &shared.counters;
        let tuning = shared.tune.read();
        let samples = u64::try_from(info.samples).unwrap_or(u64::MAX);
        let reported = info.samples_lost.unwrap_or(0);
        let mut discontinuity = info.discontinuity || self.pending_gap;
        if self.generation != Some(tuning.generation) {
            if self.generation.is_some() {
                StreamCounters::add(&counters.retunes, 1);
                discontinuity = true;
            }
            self.generation = Some(tuning.generation);
            self.timing.reset();
        }
        if info.discontinuity {
            StreamCounters::add(&counters.discontinuities, 1);
        }
        if reported > 0 {
            StreamCounters::add(&counters.samples_lost, reported);
        }
        StreamCounters::add(&counters.samples, samples);
        let first = if let Some(at) = info.received_at {
            if let Some(missing) = self.timing.observe(at, samples, reported, tuning.rate) {
                StreamCounters::add(&counters.timing_gaps, 1);
                StreamCounters::add(&counters.timing_lost_samples, missing);
                discontinuity = true;
            }
            at
        } else {
            self.timing.observe_untimed(samples, reported);
            duration_of(samples, tuning.rate)
                .and_then(|d| now.checked_sub(d))
                .unwrap_or(now)
        };
        #[allow(clippy::cast_precision_loss)] // sample rates are far below 2^53
        let metadata = BlockMetadata {
            sequence: self.sequence,
            sample_rate_hz: tuning.rate as f64,
            center_frequency_hz: tuning.frequency_hz,
            monotonic_time: Some(first),
            wall_time: Some(self.wall_time(first, now)),
            discontinuity,
        };
        self.sequence += 1;
        metadata
    }
}

/// Time of `samples` at `rate`; `None` when the rate is unknown.
fn duration_of(samples: u64, rate: u64) -> Option<Duration> {
    if rate == 0 {
        return None;
    }
    let nanos = u128::from(samples) * 1_000_000_000 / u128::from(rate);
    Some(Duration::from_nanos(
        u64::try_from(nanos).unwrap_or(u64::MAX),
    ))
}

fn run(
    lease: &mut StreamLease,
    shared: &AcquisitionShared,
    settings: &AcquisitionSettings,
    stop: &StopToken,
) {
    let Some(mut outputs) = shared.hub.take_outputs() else {
        shared.set_state(AcquisitionState::Idle);
        return;
    };
    let mut stamp = Stamp::new(settings);
    let mut format = None;
    while !stop.is_stopped() && !lease.is_ended() {
        let Some(current) = format.or_else(|| lease.wait_format(settings.read_timeout)) else {
            continue;
        };
        let Some((mut buffers, view)) = Buffers::new(current, settings) else {
            break;
        };
        shared.set_pool(Some(view));
        let flow = match &mut buffers {
            Buffers::Cu8(pool, scratch) => stream(
                pool,
                scratch,
                lease,
                shared,
                settings,
                stop,
                &mut outputs,
                &mut stamp,
            ),
            Buffers::Cs16(pool, scratch) => stream(
                pool,
                scratch,
                lease,
                shared,
                settings,
                stop,
                &mut outputs,
                &mut stamp,
            ),
            Buffers::Cf32(pool, scratch) => stream(
                pool,
                scratch,
                lease,
                shared,
                settings,
                stop,
                &mut outputs,
                &mut stamp,
            ),
        };
        match flow {
            // The reader resumed with another format after a reconnection: new buffers.
            Flow::Format(next) => {
                format = Some(next);
                stamp.interrupted();
            }
            Flow::End => break,
        }
    }
    shared.set_pool(None);
    shared.hub.return_outputs(outputs);
    shared.set_state(AcquisitionState::Idle);
}

/// The loop over one format, until the stream ends, a stop is requested or the format changes.
#[allow(clippy::too_many_arguments)] // the loop's context, passed by reference
fn stream<T>(
    pool: &BlockPool<T>,
    scratch: &mut [T],
    lease: &mut StreamLease,
    shared: &AcquisitionShared,
    settings: &AcquisitionSettings,
    stop: &StopToken,
    outputs: &mut Outputs,
    stamp: &mut Stamp,
) -> Flow
where
    T: Sample,
    SharedBlock<T>: Into<IqBlock>,
    for<'a> SampleBuffer<'a>: From<&'a mut [T]>,
{
    let counters = &shared.counters;
    let mut published: u64 = 0;
    while !stop.is_stopped() {
        outputs.adopt();
        // A file played as fast as possible waits for its consumers instead of losing blocks
        // (task 065): the only case where the producer waits. A receiver never does.
        if lease.paced_by_consumers() {
            while !stop.is_stopped() && (pool.available() == 0 || !outputs.lossless_have_room()) {
                std::thread::sleep(PACED_WAIT);
                outputs.adopt();
            }
            if stop.is_stopped() {
                break;
            }
        }
        let mut block = pool.try_acquire().ok();
        let read = match block.as_mut() {
            Some(block) => {
                let mut writer = block.write();
                let read = lease.read(
                    SampleBuffer::from(writer.buffer_mut()),
                    settings.read_timeout,
                );
                if let Ok(info) = &read {
                    // The driver wrote at most the buffer's length.
                    let _ = writer.set_len(info.samples.min(pool.block_len()));
                }
                read
            }
            // Empty pool: the device is drained all the same, never delayed.
            None => lease.read(SampleBuffer::from(&mut scratch[..]), settings.read_timeout),
        };
        let info = match read {
            Ok(info) => info,
            Err(LeaseError::Timeout) => {
                StreamCounters::add(&counters.read_timeouts, 1);
                continue;
            }
            Err(LeaseError::Interrupted(_)) => {
                StreamCounters::add(&counters.interruptions, 1);
                stamp.interrupted();
                shared.set_state(AcquisitionState::Interrupted);
                continue;
            }
            Err(LeaseError::Buffer(StreamError::FormatMismatch { expected, .. })) => {
                return Flow::Format(expected);
            }
            Err(LeaseError::Buffer(_) | LeaseError::Ended) => return Flow::End,
        };
        let now = Instant::now();
        let metadata = stamp.account(&info, shared, now);
        if shared.state() != AcquisitionState::Running {
            shared.set_state(AcquisitionState::Running);
        }
        if let Some(mut block) = block {
            *block.write().metadata_mut() = metadata;
            let block: IqBlock = block.freeze().into();
            outputs.publish(&block);
            drop(block);
            stamp.pending_gap = false;
            StreamCounters::add(&counters.blocks, 1);
            published += 1;
            published_hook(published);
        } else {
            StreamCounters::add(&counters.exhausted_blocks, 1);
            StreamCounters::add(
                &counters.exhausted_samples,
                u64::try_from(info.samples).unwrap_or(u64::MAX),
            );
            stamp.pending_gap = true;
        }
    }
    Flow::End
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_of_samples() {
        assert_eq!(
            duration_of(3_000_000, 3_000_000),
            Some(Duration::from_secs(1))
        );
        assert_eq!(duration_of(1, 0), None);
    }

    #[test]
    fn wall_times_follow_the_monotonic_clock() {
        let mut stamp = Stamp::new(&AcquisitionSettings::default());
        let (mono, wall) = stamp.wall_reference;
        let later = mono + Duration::from_millis(250);
        assert_eq!(
            stamp.wall_time(later, mono),
            wall + Duration::from_millis(250)
        );
        if let Some(earlier) = mono.checked_sub(Duration::from_millis(100)) {
            assert_eq!(
                stamp.wall_time(earlier, mono),
                wall - Duration::from_millis(100)
            );
        }
    }
}
