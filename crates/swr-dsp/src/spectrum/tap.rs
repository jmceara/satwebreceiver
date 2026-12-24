// SPDX-License-Identifier: GPL-3.0-or-later

//! The spectrum tap thread (task 048): reads its own subscription of the acquisition, converts
//! each block to `cf32`, runs the FFT engine at the configured rate and publishes the quantized
//! frames. Nothing here runs on the acquisition thread; a slow tap loses blocks of its own queue
//! (counted) and never delays acquisition.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use swr_core::{
    Cf32, Cs16, Cu8, EventBus, IqBlock, PopTimeoutError, Receiver, SharedBlock, StopToken,
};

use super::SpectrumConfig;
use super::average::Averager;
use super::frame::{SpectrumFrame, quantize_into};
use super::quality::{QualityBand, QualityMeter, QualitySmoother, SignalQuality};
use crate::convert::ToCf32;
use crate::fft::{FftConfig, FftEngine, FftLimits};

/// How long the tap waits for a block before it looks at its stop requests again.
const POLL: Duration = Duration::from_millis(50);

/// Overlap of consecutive frames at high output rates (the rate bounds it at low rates).
pub(super) const OVERLAP: f32 = 0.5;

/// State shared by a tap thread, the service and the leases of its consumers.
#[derive(Debug)]
pub(super) struct TapShared {
    pub(super) device: Arc<str>,
    /// Consumers holding a lease; the tap stops when the last one lets go. 0 is final: a tap with
    /// no lease is never leased again, a new one is started instead.
    pub(super) leases: AtomicUsize,
    /// Stop requested (by the last lease, or the service).
    pub(super) stop: AtomicBool,
    /// The thread is running (cleared when its body ends, whatever the reason).
    pub(super) running: AtomicBool,
    config: Mutex<SpectrumConfig>,
    /// Band whose quality each frame carries (task 055); changing it does not restart the FFT.
    band: Mutex<Option<QualityBand>>,
    /// The latest measurement of the band.
    quality: Mutex<Option<QualityReading>>,
    generation: AtomicU64,
    pub(super) frames: AtomicU64,
    pub(super) lost_blocks: AtomicU64,
    pub(super) discontinuities: AtomicU64,
    sample_rate_bits: AtomicU64,
    center_bits: AtomicU64,
}

impl TapShared {
    pub(super) fn new(device: &str, config: SpectrumConfig, band: Option<QualityBand>) -> Self {
        Self {
            device: Arc::from(device),
            leases: AtomicUsize::new(1),
            stop: AtomicBool::new(false),
            running: AtomicBool::new(true),
            config: Mutex::new(config),
            band: Mutex::new(band),
            quality: Mutex::new(None),
            generation: AtomicU64::new(1),
            frames: AtomicU64::new(0),
            lost_blocks: AtomicU64::new(0),
            discontinuities: AtomicU64::new(0),
            sample_rate_bits: AtomicU64::new(0),
            center_bits: AtomicU64::new(f64::NAN.to_bits()),
        }
    }

    /// Adds a lease if the tap is live (running, not stopping, at least one lease). Never revives
    /// a tap whose last lease went.
    pub(super) fn try_lease(&self) -> bool {
        if self.stop.load(Ordering::Acquire) || !self.running.load(Ordering::Acquire) {
            return false;
        }
        let mut current = self.leases.load(Ordering::Acquire);
        loop {
            if current == 0 {
                return false;
            }
            match self.leases.compare_exchange_weak(
                current,
                current + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return true,
                Err(actual) => current = actual,
            }
        }
    }

    /// Releases one lease; the last one stops the tap.
    pub(super) fn release(&self) {
        if self.leases.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.stop.store(true, Ordering::Release);
        }
    }

    /// Whether the tap runs for someone.
    pub(super) fn is_live(&self) -> bool {
        self.running.load(Ordering::Acquire)
            && !self.stop.load(Ordering::Acquire)
            && self.leases.load(Ordering::Acquire) > 0
    }

    pub(super) fn set_config(&self, config: SpectrumConfig) {
        *lock(&self.config) = config;
        self.generation.fetch_add(1, Ordering::AcqRel);
    }

    pub(super) fn set_band(&self, band: Option<QualityBand>) {
        *lock(&self.band) = band;
        *lock(&self.quality) = None;
    }

    pub(super) fn latest_quality(&self) -> Option<QualityReading> {
        *lock(&self.quality)
    }

    fn config(&self) -> SpectrumConfig {
        *lock(&self.config)
    }

    pub(super) fn sample_rate(&self) -> Option<f64> {
        let rate = f64::from_bits(self.sample_rate_bits.load(Ordering::Relaxed));
        (rate > 0.0).then_some(rate)
    }

    pub(super) fn center_frequency(&self) -> Option<f64> {
        let center = f64::from_bits(self.center_bits.load(Ordering::Relaxed));
        center.is_finite().then_some(center)
    }
}

/// A measurement of the quality band and the frame it came from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QualityReading {
    /// The measurement.
    pub quality: SignalQuality,
    /// Wall-clock time of the frame.
    pub time: SystemTime,
    /// Number of the frame in the tap.
    pub sequence: u64,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Converts a native block into `cf32` in `scratch` (grown when a block is larger than any seen);
/// returns the number of samples.
pub(super) fn convert(block: &IqBlock, scratch: &mut Vec<Cf32>) -> usize {
    fn run<S: ToCf32>(block: &SharedBlock<S>, scratch: &mut Vec<Cf32>) -> usize {
        let reader = block.read();
        let samples = reader.samples();
        if scratch.len() < samples.len() {
            scratch.resize(samples.len(), Cf32::default());
        }
        // The scratch buffer holds at least `samples.len()` samples, so this cannot fail.
        S::convert(samples, scratch).unwrap_or(0)
    }
    match block {
        IqBlock::Cu8(b) => run::<Cu8>(b, scratch),
        IqBlock::Cs16(b) => run::<Cs16>(b, scratch),
        IqBlock::Cf32(b) => run::<Cf32>(b, scratch),
    }
}

/// The body of a tap thread. Returns when stopped, when the last lease went or when the device's
/// subscription ends (the device was released).
#[allow(clippy::too_many_lines)] // one loop: receive, reconfigure, retune, compute, publish
pub(super) fn run(
    shared: &TapShared,
    mut source: Receiver<IqBlock>,
    bus: &EventBus<Arc<SpectrumFrame>>,
    limits: FftLimits,
    stop: &StopToken,
) {
    let mut engine: Option<FftEngine> = None;
    let mut scratch: Vec<Cf32> = Vec::new();
    let mut averager = Averager::new();
    let mut meter = QualityMeter::new();
    // The band measurement averaged over time, so the SNR does not jump with every frame.
    let mut smoother = QualitySmoother::default();
    let mut enbw_bins = 1.0_f64;
    let mut seen_generation = 0_u64;
    let mut rate = 0_u64;
    let mut center = f64::NAN;
    // A break in the samples (loss, retune, reconfiguration) is flagged on the next frame.
    let mut broken = false;
    loop {
        if stop.is_stopped() || shared.stop.load(Ordering::Acquire) {
            break;
        }
        let received = match source.pop_timeout(POLL) {
            Ok(received) => received,
            Err(PopTimeoutError::Timeout) => continue,
            Err(PopTimeoutError::Closed) => break,
        };
        let block = received.item;
        let metadata = block.metadata();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a rate in hertz
        let block_rate = metadata.sample_rate_hz.round().max(0.0) as u64;
        if block.is_empty() || block_rate == 0 {
            continue;
        }
        let gap = received.lost > 0 || metadata.discontinuity;
        if received.lost > 0 {
            shared
                .lost_blocks
                .fetch_add(received.lost, Ordering::Relaxed);
        }
        if metadata.discontinuity {
            shared.discontinuities.fetch_add(1, Ordering::Relaxed);
        }

        let generation = shared.generation.load(Ordering::Acquire);
        let reconfigure = generation != seen_generation || block_rate != rate;
        if reconfigure {
            seen_generation = generation;
            let config = shared.config();
            rate = block_rate;
            let fft = FftConfig {
                size: config.fft_size,
                window: config.window,
                overlap: OVERLAP,
                sample_rate: rate,
                frames_per_second: config.frames_per_second,
            };
            let built = match engine.as_mut() {
                Some(engine) => engine.reconfigure(fft, &limits).map(|()| None),
                None => FftEngine::new(fft, &limits).map(Some),
            };
            match built {
                Ok(Some(new)) => engine = Some(new),
                Ok(None) => {}
                Err(_) => {
                    // A configuration is validated before it is stored; this is the sample rate
                    // of a device the engine cannot follow. No frames until the next change.
                    engine = None;
                    seen_generation = 0;
                    continue;
                }
            }
            #[allow(clippy::cast_precision_loss)] // the rate is below 2^53
            let rate_hz = rate as f64;
            shared
                .sample_rate_bits
                .store(rate_hz.to_bits(), Ordering::Relaxed);
            averager.configure(config.average, config.fft_size);
            enbw_bins = config.window.enbw_bins();
            broken = true;
        }
        let Some(engine) = engine.as_mut() else {
            continue;
        };
        #[allow(clippy::cast_precision_loss)] // hertz below 2^53
        let block_center = metadata.center_frequency_hz as f64;
        #[allow(clippy::float_cmp)] // an exact integer carried as `f64`
        let retuned = center.is_finite() && block_center != center;
        center = block_center;
        shared
            .center_bits
            .store(block_center.to_bits(), Ordering::Relaxed);
        if gap || retuned {
            // What came before belongs to another stretch of the signal.
            engine.reset();
            averager.reset();
            smoother.reset();
            broken = true;
        }

        let count = convert(&block, &mut scratch);
        #[allow(clippy::cast_precision_loss)] // the rate is below 2^53
        let span_hz = rate as f64;
        let interval_s = 1.0 / engine.effective_frames_per_second().max(f64::MIN_POSITIVE);
        engine.process(&scratch[..count], |spectrum| {
            let Some((levels, noise_floor_db)) = averager.push(spectrum.power, interval_s) else {
                return;
            };
            let mut bins = vec![0_u8; levels.len()];
            quantize_into(levels, &mut bins);
            let sequence = shared.frames.fetch_add(1, Ordering::Relaxed);
            let time = SystemTime::now();
            let band = *lock(&shared.band);
            let quality = band
                .and_then(|band| meter.measure(levels, block_center, span_hz, enbw_bins, band))
                .map(|raw| smoother.smooth(raw, interval_s));
            *lock(&shared.quality) = quality.map(|quality| QualityReading {
                quality,
                time,
                sequence,
            });
            bus.publish(Arc::new(SpectrumFrame {
                device: Arc::clone(&shared.device),
                sequence,
                time,
                instant: Instant::now(),
                center_frequency_hz: block_center,
                span_hz,
                discontinuity: std::mem::take(&mut broken),
                noise_floor_db,
                quality,
                bins: bins.into_boxed_slice(),
            }));
        });
    }
    shared.running.store(false, Ordering::Release);
    shared.stop.store(true, Ordering::Release);
}
