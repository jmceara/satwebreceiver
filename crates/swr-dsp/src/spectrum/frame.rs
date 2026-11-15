// SPDX-License-Identifier: GPL-3.0-or-later

//! The spectrum frame the tap publishes (task 048): one FFT result, quantized to 8 bits, and the
//! resolution reduction that fits it to the width a client asked for.
//!
//! Quantization is linear in dB: `dBFS = FLOOR_DB + value · STEP_DB`, from −120 dBFS to +7.5 dBFS
//! in steps of 0.5 dB, so a full-scale complex tone (0 dBFS) is value 240 and the noise floor of
//! any supported receiver is well inside the range. Reduction takes the **maximum** of the source
//! bins that share an output bin, so a narrow carrier never disappears when the display is
//! narrower than the FFT.

use std::sync::Arc;
use std::time::{Instant, SystemTime};

use super::quality::SignalQuality;

/// dBFS of the quantized value 0. Also the lowest level a frame can show.
pub const FLOOR_DB: f32 = -120.0;
/// dB per quantization step.
pub const STEP_DB: f32 = 0.5;

/// Quantizes a level in dBFS: rounded to the nearest step, clamped to the 8-bit range (a level
/// below the floor reads 0, one above +7.5 dBFS reads 255, `NaN` reads 0).
#[must_use]
pub fn quantize_db(dbfs: f32) -> u8 {
    let steps = ((dbfs - FLOOR_DB) / STEP_DB).round();
    // The clamp bounds the value to the range of `u8`; `NaN` converts to 0.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let value = steps.clamp(0.0, 255.0) as u8;
    value
}

/// The level in dBFS a quantized value stands for.
#[must_use]
pub fn dequantize_db(value: u8) -> f32 {
    FLOOR_DB + f32::from(value) * STEP_DB
}

/// Quantizes `dbfs` into `out`, element by element (the shorter of the two decides how many).
pub fn quantize_into(dbfs: &[f32], out: &mut [u8]) {
    for (o, &level) in out.iter_mut().zip(dbfs) {
        *o = quantize_db(level);
    }
}

/// Reduces `source` to `out.len()` bins taking the maximum of each group: output bin `j` covers
/// the source bins `⌊j·N/W⌋ .. ⌊(j+1)·N/W⌋` (`N` = source length, `W` = output length), so every
/// source bin belongs to exactly one output bin and the highest value of the spectrum is kept.
///
/// An output as long as the source is a copy. An output longer than the source, or empty, writes
/// nothing (the caller never asks for more bins than the FFT has). Allocates nothing.
pub fn reduce_max(source: &[u8], out: &mut [u8]) {
    let (n, w) = (source.len(), out.len());
    if w == 0 || w > n {
        return;
    }
    if w == n {
        out.copy_from_slice(source);
        return;
    }
    // Indices stay below 2^32 (the FFT is at most 65 536 bins, the width a few thousand), so the
    // products fit `u64` with room to spare.
    let (n64, w64) = (n as u64, w as u64);
    #[allow(clippy::cast_possible_truncation)] // a boundary is at most `n`
    let edge = |j: u64| (j * n64 / w64) as usize;
    for (j, o) in out.iter_mut().enumerate() {
        let (start, end) = (edge(j as u64), edge(j as u64 + 1));
        *o = source[start..end].iter().copied().max().unwrap_or(0);
    }
}

/// One spectrum as the tap publishes it, shared by every consumer (`Arc`): the computation is done
/// once, whatever the number of clients.
#[derive(Debug)]
pub struct SpectrumFrame {
    /// Identifier of the device the samples came from.
    pub device: Arc<str>,
    /// Number of the frame since the tap started, from 0; a gap is a frame the tap did not
    /// publish (it never skips by itself, so a gap seen by a consumer is its own loss).
    pub sequence: u64,
    /// Wall-clock time the frame was computed.
    pub time: SystemTime,
    /// Monotonic time the frame was computed (rate limiting of the consumers).
    pub instant: Instant,
    /// Center frequency of the device when the frame was captured, hertz.
    pub center_frequency_hz: f64,
    /// Span of the frame in hertz: the sample rate. The bins cover the center frequency ± span/2.
    pub span_hz: f64,
    /// Samples were lost or the device was retuned just before this frame: the first frame after
    /// such a break.
    pub discontinuity: bool,
    /// Noise floor estimate in dBFS: the median of the bins of the (averaged) spectrum at full
    /// FFT resolution, before quantization and reduction.
    pub noise_floor_db: f32,
    /// Measurement of the selected quality band on this frame (task 055); `None` while no band
    /// is selected or when the band cannot be measured on this spectrum.
    pub quality: Option<SignalQuality>,
    /// Quantized levels (see [`dequantize_db`]), ascending frequency, DC-centered: bin `i` of `N`
    /// is at `center + (i − N/2)·span/N`.
    pub bins: Box<[u8]>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantization_is_linear_clamped_and_invertible_within_a_step() {
        assert_eq!(quantize_db(-120.0), 0);
        assert_eq!(quantize_db(-200.0), 0);
        assert_eq!(quantize_db(0.0), 240);
        assert_eq!(quantize_db(7.5), 255);
        assert_eq!(quantize_db(40.0), 255);
        assert_eq!(quantize_db(f32::NAN), 0);
        assert_eq!(quantize_db(f32::NEG_INFINITY), 0);
        for tenth in -1200_i16..=75 {
            let level = f32::from(tenth) / 10.0;
            let back = dequantize_db(quantize_db(level));
            assert!(
                (back - level).abs() <= STEP_DB / 2.0 + 1e-4,
                "{level} -> {back}"
            );
        }
    }

    #[test]
    fn reduction_keeps_the_maximum_of_each_group_and_covers_every_source_bin() {
        let source: Vec<u8> = (0..10).collect();
        let mut out = [0u8; 5];
        reduce_max(&source, &mut out);
        assert_eq!(out, [1, 3, 5, 7, 9]);
        // Groups of unequal size: 10 into 3 is 3, 3 and 4 bins.
        let mut out = [0u8; 3];
        reduce_max(&source, &mut out);
        assert_eq!(out, [2, 5, 9]);
    }

    #[test]
    fn reduction_to_the_same_width_is_a_copy_and_to_a_wider_one_writes_nothing() {
        let source = [3u8, 1, 4, 1, 5];
        let mut same = [0u8; 5];
        reduce_max(&source, &mut same);
        assert_eq!(same, source);
        let mut wider = [9u8; 8];
        reduce_max(&source, &mut wider);
        assert_eq!(wider, [9u8; 8]);
        reduce_max(&source, &mut []);
    }

    #[test]
    fn reduction_preserves_a_single_peak_at_every_position_and_width() {
        for peak in [0usize, 1, 511, 512, 1022, 1023] {
            let mut source = vec![10u8; 1024];
            source[peak] = 200;
            for width in [1usize, 2, 3, 7, 100, 333, 640, 1023, 1024] {
                let mut out = vec![0u8; width];
                reduce_max(&source, &mut out);
                assert_eq!(out.iter().copied().max(), Some(200), "{peak} / {width}");
                let carriers = out.iter().copied().filter(|&v| v == 200).count();
                assert_eq!(carriers, 1, "{peak} / {width}");
            }
        }
    }
}
