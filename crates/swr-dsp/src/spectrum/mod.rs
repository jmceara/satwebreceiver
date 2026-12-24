// SPDX-License-Identifier: GPL-3.0-or-later

//! The spectrum service (task 048, `docs/modules/swr-dsp.md#spectrum-service`): a tap on the
//! acquisition stream of a device that runs the FFT engine and publishes compact quantized
//! frames, one computation shared by every consumer.
//!
//! The service knows no device and no transport. The composition root injects how to open a
//! `spectrum` subscription to a device ([`SpectrumSource`]); the consumers (the WebSocket
//! channel of `swr-api`) subscribe to the frames ([`Spectrum::subscribe`]) and hold a
//! [`SpectrumLease`] for as long as they want the device's tap to run. The tap thread starts with
//! the first lease and stops with the last, so an unwatched device costs nothing.
//!
//! Frames are published on a bounded, lossy event bus: a consumer that cannot keep up loses
//! frames of its own subscription, never the tap's time, and nothing here ever waits for a
//! consumer or reaches back into the acquisition stage.

mod average;
mod frame;
mod probe;
mod quality;
mod tap;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use swr_core::{
    ErrorClass, EventBus, IqBlock, Receiver, Subscription, ThreadHandle, ThreadManager, ThreadRole,
    ThreadSpec,
};

use crate::error::DspError;
use crate::fft::{FftConfig, FftLimits, Window};

pub use average::{
    AverageConfig, AverageMode, MAX_BLOCK, MAX_TIME_CONSTANT_MS, MIN_BLOCK, MIN_TIME_CONSTANT_MS,
};
pub use frame::{
    FLOOR_DB, STEP_DB, SpectrumFrame, dequantize_db, quantize_db, quantize_into, reduce_max,
};
pub use probe::{PROBE_SPECTRA, measure_band};
pub use quality::{
    GOOD_SNR_DB, MIN_BAND_BINS, NOISE_CUT_DB, OCCUPIED_FRACTION, OCCUPIED_MIN_SNR_DB,
    QUALITY_SMOOTHING_S, QualityBand, QualityLevel, QualityMeter, QualitySmoother, SNR_MAX_DB,
    SNR_MIN_DB, SignalQuality, USABLE_SNR_DB, WEAK_SNR_DB,
};
pub use tap::QualityReading;
use tap::{OVERLAP, TapShared};

/// Most devices whose tap runs at the same time.
pub const MAX_TAPS: usize = 4;
/// Most devices that can hold a stored configuration.
pub const MAX_CONFIGURED: usize = 64;
/// Smallest FFT size of the default configuration and largest default rate.
const DEFAULT_FFT_SIZE: usize = 2048;
const DEFAULT_FRAMES_PER_SECOND: u32 = 15;
/// Longest wait for a tap that was told to stop when its device is wanted again.
const REPLACE_TIMEOUT: Duration = Duration::from_millis(500);
/// Longest wait for the taps at shutdown.
const STOP_TIMEOUT: Duration = Duration::from_secs(5);

/// Opens a `spectrum` subscription to the samples of a device (starting its stream when needed).
/// Injected by the composition root.
pub type SpectrumSource =
    Arc<dyn Fn(&str) -> Result<Receiver<IqBlock>, Box<swr_core::Error>> + Send + Sync>;

/// What the operator can change: the FFT of a device's spectrum.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpectrumConfig {
    /// Number of bins, a power of two within the limits of the performance profile.
    pub fft_size: usize,
    /// Analysis window.
    pub window: Window,
    /// Frames computed per second, within the limits of the performance profile.
    pub frames_per_second: u32,
    /// Averaging of the spectra (off by default).
    pub average: AverageConfig,
}

impl SpectrumConfig {
    /// The default configuration within `limits`: 2 048 bins, Hann, 15 frames per second, each
    /// reduced to the limit when the profile is lower.
    #[must_use]
    pub fn default_for(limits: &FftLimits) -> Self {
        Self {
            fft_size: DEFAULT_FFT_SIZE.min(limits.max_size),
            window: Window::Hann,
            frames_per_second: DEFAULT_FRAMES_PER_SECOND.min(limits.max_frames_per_second),
            average: AverageConfig::default(),
        }
    }

    /// Checks the configuration against the limits of the profile.
    ///
    /// # Errors
    ///
    /// `FftSizeNotAllowed`, `FftRateNotAllowed` or `InvalidParameter` (the averaging).
    pub fn validate(&self, limits: &FftLimits) -> Result<(), DspError> {
        self.average.validate()?;
        FftConfig {
            size: self.fft_size,
            window: self.window,
            overlap: OVERLAP,
            sample_rate: 1,
            frames_per_second: self.frames_per_second,
        }
        .validate(limits)
    }
}

/// Errors of the spectrum service.
#[derive(Debug, thiserror::Error)]
pub enum SpectrumError {
    /// The configuration is not allowed (its own code and class).
    #[error("{0}")]
    Config(#[from] DspError),
    /// The device could not be opened for the tap (its own error, for example
    /// `device.not_connected`).
    #[error("{0}")]
    Source(Box<swr_core::Error>),
    /// [`MAX_TAPS`] taps run already, or [`MAX_CONFIGURED`] devices hold a configuration.
    #[error("at most {limit} devices can have a spectrum at the same time")]
    TooMany {
        /// The limit.
        limit: usize,
    },
    /// The tap thread could not be started.
    #[error("the spectrum tap could not be started")]
    Unavailable {
        /// Detail for the log.
        detail: String,
    },
}

impl SpectrumError {
    /// Stable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Config(error) => error.code(),
            Self::Source(error) => error.code(),
            Self::TooMany { .. } => "dsp.spectrum_limit",
            Self::Unavailable { .. } => "dsp.spectrum_unavailable",
        }
    }

    /// Class.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::Config(error) => error.class(),
            Self::Source(error) => error.class(),
            Self::TooMany { .. } => ErrorClass::ResourceLimitExceeded,
            Self::Unavailable { .. } => ErrorClass::TemporarilyUnavailable,
        }
    }
}

impl From<SpectrumError> for swr_core::Error {
    fn from(error: SpectrumError) -> Self {
        match error {
            SpectrumError::Config(error) => error.into(),
            SpectrumError::Source(error) => *error,
            SpectrumError::Unavailable { detail } => swr_core::Error::new(
                "dsp",
                "dsp.spectrum_unavailable",
                ErrorClass::TemporarilyUnavailable,
                "The spectrum could not be started.",
            )
            .with_detail(detail),
            other @ SpectrumError::TooMany { .. } => {
                swr_core::Error::new("dsp", other.code(), other.class(), other.to_string())
            }
        }
    }
}

/// What a device's tap is doing now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpectrumStatus {
    /// Whether the tap runs (a consumer holds a lease and the device streams to it).
    pub running: bool,
    /// Leases held.
    pub consumers: usize,
    /// Sample rate of the last block, hertz.
    pub sample_rate_hz: Option<f64>,
    /// Center frequency of the last block, hertz.
    pub center_frequency_hz: Option<f64>,
    /// Frames published since the tap started.
    pub frames_published: u64,
    /// Blocks the tap's own queue lost since it started (it was too slow); the acquisition is
    /// never affected.
    pub blocks_lost: u64,
    /// Breaks reported by acquisition (sample loss) since the tap started.
    pub discontinuities: u64,
}

/// A consumer's claim on the tap of a device: the tap runs while at least one lease exists.
/// Dropping the last lease asks the tap thread to stop (it ends within a fraction of a second and
/// releases its subscription); dropping never waits.
#[derive(Debug)]
pub struct SpectrumLease {
    shared: Arc<TapShared>,
}

impl SpectrumLease {
    /// The device the lease is for.
    #[must_use]
    pub fn device(&self) -> &str {
        &self.shared.device
    }

    /// Whether the tap still runs. It does not after the device was released: the lease is then
    /// of no use and the consumer may take a new one when the device is back.
    #[must_use]
    pub fn is_live(&self) -> bool {
        self.shared.is_live()
    }
}

impl Drop for SpectrumLease {
    fn drop(&mut self) {
        self.shared.release();
    }
}

struct Tap {
    shared: Arc<TapShared>,
    handle: ThreadHandle,
}

struct Inner {
    source: SpectrumSource,
    limits: FftLimits,
    threads: ThreadManager,
    bus: EventBus<Arc<SpectrumFrame>>,
    configs: Mutex<HashMap<String, SpectrumConfig>>,
    bands: Mutex<HashMap<String, QualityBand>>,
    taps: Mutex<HashMap<String, Tap>>,
    counter: AtomicU64,
}

/// The spectrum service. Cloning shares it.
#[derive(Clone)]
pub struct Spectrum {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Spectrum {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Spectrum").finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Spectrum {
    /// A service opening its sources with `source`, bounded by `limits` (from the performance
    /// profile), whose tap threads are created by `threads` (role `low_priority`,
    /// `swr-spec-<n>`).
    #[must_use]
    pub fn new(source: SpectrumSource, limits: FftLimits, threads: ThreadManager) -> Self {
        Self {
            inner: Arc::new(Inner {
                source,
                limits,
                threads,
                bus: EventBus::new(),
                configs: Mutex::new(HashMap::new()),
                bands: Mutex::new(HashMap::new()),
                taps: Mutex::new(HashMap::new()),
                counter: AtomicU64::new(0),
            }),
        }
    }

    /// The limits in force.
    #[must_use]
    pub fn limits(&self) -> FftLimits {
        self.inner.limits
    }

    /// Subscribes to the frames of every device, with a queue of `capacity` frames; the oldest is
    /// lost when it is full (counted by the subscription).
    #[must_use]
    pub fn subscribe(&self, capacity: usize) -> Subscription<Arc<SpectrumFrame>> {
        self.inner.bus.subscribe(capacity)
    }

    /// Publishes a frame as if a tap had computed it, to test the consumers of the frames
    /// without a device (feature `test-support`; never in the binary).
    #[cfg(feature = "test-support")]
    pub fn inject(&self, frame: SpectrumFrame) {
        self.inner.bus.publish(Arc::new(frame));
    }

    /// The configuration of a device: what was set, else the default within the limits.
    #[must_use]
    pub fn config(&self, device: &str) -> SpectrumConfig {
        lock(&self.inner.configs)
            .get(device)
            .copied()
            .unwrap_or_else(|| SpectrumConfig::default_for(&self.inner.limits))
    }

    /// Changes the configuration of a device; a running tap applies it at its next block (its
    /// history is cleared, so the first frame follows after one FFT of samples).
    ///
    /// # Errors
    ///
    /// `Config` for a value the profile does not allow; `TooMany` beyond [`MAX_CONFIGURED`]
    /// devices.
    pub fn configure(&self, device: &str, config: SpectrumConfig) -> Result<(), SpectrumError> {
        config.validate(&self.inner.limits)?;
        {
            let mut configs = lock(&self.inner.configs);
            if !configs.contains_key(device) && configs.len() >= MAX_CONFIGURED {
                return Err(SpectrumError::TooMany {
                    limit: MAX_CONFIGURED,
                });
            }
            configs.insert(device.to_owned(), config);
        }
        if let Some(tap) = lock(&self.inner.taps).get(device) {
            tap.shared.set_config(config);
        }
        Ok(())
    }

    /// The band whose quality the frames of a device carry, if one was selected.
    #[must_use]
    pub fn quality_band(&self, device: &str) -> Option<QualityBand> {
        lock(&self.inner.bands).get(device).copied()
    }

    /// Selects (`Some`) or clears (`None`) the band whose signal quality is measured on every
    /// frame of a device (task 055). A running tap applies it at its next frame without
    /// restarting its FFT; the last measurement is dropped. Held in memory only.
    ///
    /// # Errors
    ///
    /// `Config` for a band that is not valid; `TooMany` beyond [`MAX_CONFIGURED`] devices.
    pub fn set_quality_band(
        &self,
        device: &str,
        band: Option<QualityBand>,
    ) -> Result<(), SpectrumError> {
        if let Some(band) = band {
            band.validate()?;
        }
        {
            let mut bands = lock(&self.inner.bands);
            match band {
                Some(band) => {
                    if !bands.contains_key(device) && bands.len() >= MAX_CONFIGURED {
                        return Err(SpectrumError::TooMany {
                            limit: MAX_CONFIGURED,
                        });
                    }
                    bands.insert(device.to_owned(), band);
                }
                None => {
                    bands.remove(device);
                }
            }
        }
        if let Some(tap) = lock(&self.inner.taps).get(device) {
            tap.shared.set_band(band);
        }
        Ok(())
    }

    /// The latest measurement of the quality band of a device; `None` while its tap does not run,
    /// no band is selected or none was measured yet.
    #[must_use]
    pub fn quality(&self, device: &str) -> Option<QualityReading> {
        let taps = lock(&self.inner.taps);
        let shared = &taps.get(device)?.shared;
        if shared.is_live() {
            shared.latest_quality()
        } else {
            None
        }
    }

    /// What the tap of a device is doing; all zero and not running when it is not started.
    #[must_use]
    pub fn status(&self, device: &str) -> SpectrumStatus {
        let taps = lock(&self.inner.taps);
        match taps.get(device) {
            Some(tap) => {
                let shared = &tap.shared;
                SpectrumStatus {
                    running: shared.is_live(),
                    consumers: shared.leases.load(Ordering::Acquire),
                    sample_rate_hz: shared.sample_rate(),
                    center_frequency_hz: shared.center_frequency(),
                    frames_published: shared.frames.load(Ordering::Relaxed),
                    blocks_lost: shared.lost_blocks.load(Ordering::Relaxed),
                    discontinuities: shared.discontinuities.load(Ordering::Relaxed),
                }
            }
            None => SpectrumStatus {
                running: false,
                consumers: 0,
                sample_rate_hz: None,
                center_frequency_hz: None,
                frames_published: 0,
                blocks_lost: 0,
                discontinuities: 0,
            },
        }
    }

    /// Takes a lease on the tap of `device`, starting the tap (and the device's stream) when no
    /// consumer holds one. May wait for the device's worker: call it from a thread that may
    /// block.
    ///
    /// # Errors
    ///
    /// `Source` with the device's own error (`device.not_connected`, `device.subscriber_limit`,
    /// …); `TooMany` beyond [`MAX_TAPS`] running taps; `Unavailable` when the thread cannot be
    /// created.
    pub fn acquire(&self, device: &str) -> Result<SpectrumLease, SpectrumError> {
        let mut taps = lock(&self.inner.taps);
        if let Some(tap) = taps.get(device)
            && tap.shared.try_lease()
        {
            return Ok(SpectrumLease {
                shared: Arc::clone(&tap.shared),
            });
        }
        let live = taps
            .iter()
            .filter(|(name, tap)| name.as_str() != device && tap.shared.is_live())
            .count();
        if live >= MAX_TAPS {
            return Err(SpectrumError::TooMany { limit: MAX_TAPS });
        }
        let source = (self.inner.source)(device).map_err(SpectrumError::Source)?;
        let config = self.config(device);
        let shared = Arc::new(TapShared::new(device, config, self.quality_band(device)));
        let number = self.inner.counter.fetch_add(1, Ordering::Relaxed);
        let (worker, bus, limits) = (
            Arc::clone(&shared),
            self.inner.bus.clone(),
            self.inner.limits,
        );
        let mut source = Some(source);
        let handle = self
            .inner
            .threads
            .spawn(
                ThreadSpec::new(format!("swr-spec-{number}"), ThreadRole::LowPriority),
                move |stop| {
                    if let Some(source) = source.take() {
                        tap::run(&worker, source, &bus, limits, stop);
                    }
                    Ok(())
                },
            )
            .map_err(|error| SpectrumError::Unavailable {
                detail: format!("spectrum thread: {error}"),
            })?;
        let lease = SpectrumLease {
            shared: Arc::clone(&shared),
        };
        // The tap that ended or was told to stop is replaced; it finishes by itself.
        if let Some(old) = taps.insert(device.to_owned(), Tap { shared, handle }) {
            old.shared.stop.store(true, Ordering::Release);
            old.handle.stop();
            let _ = old.handle.join_timeout(REPLACE_TIMEOUT);
        }
        Ok(lease)
    }

    /// Stops every tap and waits for them (application shutdown).
    pub fn stop_all(&self) {
        let all: Vec<Tap> = lock(&self.inner.taps).drain().map(|(_, tap)| tap).collect();
        for tap in &all {
            tap.shared.stop.store(true, Ordering::Release);
            tap.handle.stop();
        }
        for tap in &all {
            let _ = tap.handle.join_timeout(STOP_TIMEOUT);
        }
    }
}

#[cfg(test)]
mod tests;
