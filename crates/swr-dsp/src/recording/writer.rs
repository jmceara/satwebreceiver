// SPDX-License-Identifier: GPL-3.0-or-later

//! The writer of one recording: consumes the recorder's subscription to the acquisition and
//! appends the samples, unchanged, to the data file through a large buffer. Runs on its own thread
//! (`swr-rec-<n>`); a slow disk lets the subscription's queue fill, whose drops are annotated here,
//! and never reaches the acquisition thread.

use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha512};
use swr_core::{IqBlock, LatencyHistogram, PopTimeoutError, Receiver, SampleFormat, StopToken};

use super::sigmf::{Capture, Loss, LossCause, Metadata};
use super::{FreeSpace, RecordingLimits, StopReason};

/// Size of the write buffer.
pub(crate) const WRITE_BUFFER: usize = 1 << 20;
/// Longest wait for a block before the limits and the stop request are checked again.
const POLL: Duration = Duration::from_millis(100);
/// Interval of the free-space check while recording.
const SPACE_CHECK: Duration = Duration::from_secs(1);

/// Counters of a running recording, read by the manager for the listing.
#[derive(Debug, Default)]
pub(crate) struct Progress {
    pub(crate) samples: AtomicU64,
    pub(crate) bytes: AtomicU64,
    pub(crate) losses: AtomicU64,
}

/// Everything the writer owns.
pub(crate) struct Writer {
    pub(crate) source: Receiver<IqBlock>,
    pub(crate) data: BufWriter<File>,
    pub(crate) meta_path: PathBuf,
    pub(crate) data_dir: PathBuf,
    pub(crate) meta: Metadata,
    pub(crate) limits: RecordingLimits,
    pub(crate) free_space: FreeSpace,
    pub(crate) progress: Arc<Progress>,
    /// Latency from acquisition to the write of each block (task 066).
    pub(crate) latency: Arc<LatencyHistogram>,
}

/// Appends the samples of a block to `out` as little-endian bytes (the `SigMF` datatypes `cu8`,
/// `ci16_le`, `cf32_le`), without changing them.
pub(crate) fn encode(block: &IqBlock, out: &mut Vec<u8>) {
    out.clear();
    match block {
        IqBlock::Cu8(b) => {
            for s in b.read().samples() {
                out.push(s.i);
                out.push(s.q);
            }
        }
        IqBlock::Cs16(b) => {
            for s in b.read().samples() {
                out.extend_from_slice(&s.i.to_le_bytes());
                out.extend_from_slice(&s.q.to_le_bytes());
            }
        }
        IqBlock::Cf32(b) => {
            for s in b.read().samples() {
                out.extend_from_slice(&s.re.to_le_bytes());
                out.extend_from_slice(&s.im.to_le_bytes());
            }
        }
    }
}

impl Writer {
    /// Runs until a stop, a limit, the end of the source or a write failure; then finalizes the
    /// files. Returns why it stopped.
    #[allow(clippy::too_many_lines)] // one loop over the blocks, each step commented
    pub(crate) fn run(mut self, stop: &StopToken, shutdown: &AtomicBool) -> StopReason {
        let mut buffer = Vec::new();
        let mut hash = Sha512::new();
        let mut format: Option<SampleFormat> = None;
        let mut rate = 0.0_f64;
        let mut frequency = 0_u64;
        let mut written_samples = 0_u64;
        let mut written_bytes = 0_u64;
        let mut next_space_check = Instant::now() + SPACE_CHECK;
        let reason = loop {
            if stop.is_stopped() {
                break if shutdown.load(Ordering::Acquire) {
                    StopReason::Shutdown
                } else {
                    StopReason::Requested
                };
            }
            if Instant::now() >= next_space_check {
                next_space_check = Instant::now() + SPACE_CHECK;
                if self.low_space() {
                    break StopReason::LowSpace;
                }
            }
            let received = match self.source.pop_timeout(POLL) {
                Ok(received) => received,
                Err(PopTimeoutError::Timeout) => continue,
                Err(PopTimeoutError::Closed) => break StopReason::SourceEnded,
            };
            let block = received.item;
            let metadata = block.metadata();
            let samples = u64::try_from(block.len()).unwrap_or(u64::MAX);
            match format {
                None => {
                    format = Some(block.format());
                    rate = metadata.sample_rate_hz;
                    frequency = metadata.center_frequency_hz;
                    self.meta.format = format;
                    self.meta.sample_rate = rate;
                    self.meta.add_capture(Capture {
                        sample_start: 0,
                        frequency_hz: frequency,
                        datetime: metadata.wall_time,
                    });
                    // The sidecar exists as soon as samples do, so a partial recording is
                    // readable after a crash.
                    if self.meta.write(&self.meta_path).is_err() {
                        break StopReason::WriteFailed;
                    }
                }
                Some(current) if current != block.format() => break StopReason::FormatChanged,
                Some(_) => {
                    #[allow(clippy::float_cmp)] // rates are exact integers carried as f64
                    if metadata.sample_rate_hz != rate {
                        break StopReason::RateChanged;
                    }
                    if received.lost > 0 {
                        self.loss(Loss {
                            sample_start: written_samples,
                            lost_blocks: Some(received.lost),
                            lost_samples_estimate: Some(received.lost.saturating_mul(samples)),
                            cause: LossCause::Queue,
                        });
                    } else if metadata.discontinuity {
                        self.loss(Loss {
                            sample_start: written_samples,
                            lost_blocks: None,
                            lost_samples_estimate: None,
                            cause: LossCause::Acquisition,
                        });
                    }
                    if metadata.center_frequency_hz != frequency {
                        frequency = metadata.center_frequency_hz;
                        self.meta.add_capture(Capture {
                            sample_start: written_samples,
                            frequency_hz: frequency,
                            datetime: metadata.wall_time,
                        });
                    }
                }
            }
            encode(&block, &mut buffer);
            drop(block);
            let bytes = u64::try_from(buffer.len()).unwrap_or(u64::MAX);
            if written_bytes.saturating_add(bytes) > self.limits.max_bytes {
                break StopReason::SizeLimit;
            }
            if self.data.write_all(&buffer).is_err() {
                break StopReason::WriteFailed;
            }
            hash.update(&buffer);
            if let Some(acquired) = metadata.monotonic_time {
                self.latency.record(acquired.elapsed());
            }
            written_samples += samples;
            written_bytes += bytes;
            self.progress
                .samples
                .store(written_samples, Ordering::Relaxed);
            self.progress.bytes.store(written_bytes, Ordering::Relaxed);
            #[allow(clippy::cast_precision_loss)] // sample counts far below 2^52
            if rate > 0.0 && written_samples as f64 / rate >= self.limits.max_duration.as_secs_f64()
            {
                break StopReason::DurationLimit;
            }
        };
        self.finish(reason, written_samples, hash)
    }

    fn loss(&mut self, loss: Loss) {
        self.progress.losses.fetch_add(1, Ordering::Relaxed);
        self.meta.add_loss(loss);
    }

    fn low_space(&self) -> bool {
        (self.free_space)(&self.data_dir).is_some_and(|free| free < self.limits.min_free_bytes)
    }

    /// Flushes and syncs the data file, then writes the final sidecar with the hash.
    fn finish(mut self, reason: StopReason, samples: u64, hash: Sha512) -> StopReason {
        let flushed = self
            .data
            .flush()
            .and_then(|()| self.data.get_ref().sync_all())
            .is_ok();
        let reason = if flushed {
            reason
        } else {
            StopReason::WriteFailed
        };
        let digest = hash.finalize();
        let mut hex = String::with_capacity(digest.len() * 2);
        for byte in digest {
            let _ = write!(hex, "{byte:02x}");
        }
        self.meta.samples = samples;
        self.meta.sha512 = flushed.then_some(hex);
        self.meta.state = if flushed { "complete" } else { "incomplete" };
        self.meta.stop_reason = Some(reason.name());
        // A failure here leaves the sidecar of the start: still readable, marked `recording`.
        let _ = self.meta.write(&self.meta_path);
        reason
    }
}
