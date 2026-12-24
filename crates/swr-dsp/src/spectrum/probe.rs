// SPDX-License-Identifier: GPL-3.0-or-later

//! One measurement of a band without a tap (task 424): a few spectra of a subscription, averaged
//! in linear power and measured by the same [`QualityMeter`] as the frames of a tap. For the
//! station's own history of the SNR, which must exist when nobody watches the spectrum and must
//! not touch the band or the configuration an operator chose.

use std::time::{Duration, Instant};

use swr_core::{Cf32, IqBlock, Receiver};

use super::quality::{QualityBand, QualityMeter, SignalQuality};
use super::{SpectrumConfig, tap};
use crate::fft::{FftConfig, FftEngine, FftLimits};

/// Spectra averaged in one measurement: over the hundreds of bins of a band the power and the
/// noise are then known to a few hundredths of a decibel.
pub const PROBE_SPECTRA: u32 = 12;
/// How long one wait for a block lasts.
const POLL: Duration = Duration::from_millis(50);

/// Measures `band` once in the samples of `source`, over [`PROBE_SPECTRA`] spectra. `None` when
/// they do not arrive within `timeout`, when the tuning or the rate changes meanwhile, or when the
/// band is not in the span ([`QualityMeter::measure`]).
#[must_use]
pub fn measure_band(
    source: &mut Receiver<IqBlock>,
    limits: &FftLimits,
    band: QualityBand,
    timeout: Duration,
) -> Option<SignalQuality> {
    let deadline = Instant::now() + timeout;
    let config = SpectrumConfig::default_for(limits);
    let mut scratch: Vec<Cf32> = Vec::new();
    let mut sums = vec![0.0_f64; config.fft_size];
    let mut spectra = 0_u32;
    let mut tuned: Option<(u64, i64, FftEngine)> = None;
    while spectra < PROBE_SPECTRA {
        let now = Instant::now();
        if now >= deadline {
            return None;
        }
        let received = match source.pop_timeout(POLL.min(deadline - now)) {
            Ok(received) => received,
            Err(swr_core::PopTimeoutError::Timeout) => continue,
            Err(swr_core::PopTimeoutError::Closed) => return None,
        };
        let block = received.item;
        let metadata = block.metadata();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a rate in hertz
        let rate = metadata.sample_rate_hz.round().max(0.0) as u64;
        #[allow(clippy::cast_possible_wrap)] // hertz, far below 2^63
        let center = metadata.center_frequency_hz as i64;
        if block.is_empty() || rate == 0 {
            continue;
        }
        if tuned.is_none() {
            let fft = FftConfig {
                size: config.fft_size,
                window: config.window,
                overlap: tap::OVERLAP,
                sample_rate: rate,
                frames_per_second: config.frames_per_second,
            };
            tuned = Some((rate, center, FftEngine::new(fft, limits).ok()?));
        }
        let (first_rate, first_center, engine) = tuned.as_mut()?;
        if *first_rate != rate || *first_center != center {
            return None;
        }
        if received.lost > 0 || metadata.discontinuity {
            engine.reset();
        }
        let count = tap::convert(&block, &mut scratch);
        engine.process(&scratch[..count], |spectrum| {
            for (sum, &power) in sums.iter_mut().zip(spectrum.power) {
                *sum += f64::from(power);
            }
            spectra += 1;
        });
    }
    let (rate, center, _) = tuned?;
    #[allow(clippy::cast_possible_truncation)] // a level in dB
    let levels: Vec<f32> = sums
        .iter()
        .map(|sum| (10.0 * (sum / f64::from(spectra)).max(1e-30).log10()) as f32)
        .collect();
    #[allow(clippy::cast_precision_loss)] // hertz below 2^53
    let (center, span) = (center as f64, rate as f64);
    QualityMeter::new().measure(&levels, center, span, config.window.enbw_bins(), band)
}
