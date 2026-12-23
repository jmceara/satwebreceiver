// SPDX-License-Identifier: GPL-3.0-or-later

//! Matched filter and symbol timing in one step: a bank of root-raised-cosine filters, one per
//! fraction of a sample, gives the signal at the centre of each symbol and half way between, and
//! the Gardner detector drives the position. The detector does not use the carrier phase, so the
//! timing settles before the carrier is known.

use std::f64::consts::PI;

use rustfft::num_complex::Complex32;
use swr_core::Cf32;

use crate::simd::dot_real_complex;

/// Fractions of a sample.
const PHASES: usize = 128;
/// Symbols the filter spans to each side.
const HALF_SPAN: f64 = 8.0;
/// Loop bandwidth, radians per symbol, and damping.
const BANDWIDTH: f64 = 0.001;
const DAMPING: f64 = 1.0;
/// Largest symbol rate error followed.
const MAX_DEVIATION: f64 = 5e-4;
/// Symbols over which the power is averaged.
const POWER_SYMBOLS: f32 = 1000.0;

/// Root-raised-cosine pulse, `t` in symbols, unit energy.
fn pulse(t: f64, roll_off: f64) -> f64 {
    let b = roll_off;
    if t.abs() < 1e-9 {
        1.0 - b + 4.0 * b / PI
    } else if (4.0 * b * t).abs() > 1.0 - 1e-7 && (4.0 * b * t).abs() < 1.0 + 1e-7 {
        let a = PI / (4.0 * b);
        b / 2_f64.sqrt() * ((1.0 + 2.0 / PI) * a.sin() + (1.0 - 2.0 / PI) * a.cos())
    } else {
        let a = PI * t;
        ((a * (1.0 - b)).sin() + 4.0 * b * t * (a * (1.0 + b)).cos())
            / (a * (1.0 - (4.0 * b * t).powi(2)))
    }
}

/// Slope of the detector for unit power: the Gardner characteristic of a raised-cosine pulse.
fn detector_slope(roll_off: f64) -> f64 {
    // 4 sin(pi b / 2) / (pi (4 - b^2)) is the amplitude of the component at the symbol rate, twice
    // for the two halves of the difference; the slope of its sine is 2 pi times that.
    2.0 * PI * 8.0 * (PI * roll_off / 2.0).sin() / (PI * (4.0 - roll_off * roll_off)) / 2.0
}

#[derive(Clone, Debug)]
pub(super) struct SymbolTiming {
    /// Filters one after the other, `taps` each, one more than [`PHASES`].
    bank: Vec<f32>,
    taps: usize,
    /// Samples not consumed yet; `position` is relative to the first.
    history: Vec<Cf32>,
    /// Start of the filter of the next symbol centre.
    position: f64,
    nominal: f64,
    period: f64,
    proportional: f64,
    integral: f64,
    last: Complex32,
    power: f32,
}

impl SymbolTiming {
    pub(super) fn new(samples_per_symbol: f64, roll_off: f64, max_block: usize) -> Self {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // At most 129.
        let half = (HALF_SPAN * samples_per_symbol).ceil() as usize;
        let taps = 2 * half;
        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
        let bank = (0..=PHASES)
            .flat_map(|phase| {
                (0..taps).map(move |k| {
                    // The filter whose output is centred `half - 1 + fraction` samples after its
                    // start.
                    let fraction = phase as f64 / PHASES as f64;
                    let t = (k as f64 - (half - 1) as f64 - fraction) / samples_per_symbol;
                    (pulse(t, roll_off) / samples_per_symbol.sqrt()) as f32
                })
            })
            .collect();
        // Second-order loop on a detector of known slope, in symbols; the correction is applied
        // in samples.
        let slope = detector_slope(roll_off);
        let denominator = 1.0 + 2.0 * DAMPING * BANDWIDTH + BANDWIDTH * BANDWIDTH;
        Self {
            bank,
            taps,
            history: Vec::with_capacity(max_block + 2 * taps + 8),
            position: samples_per_symbol,
            nominal: samples_per_symbol,
            period: samples_per_symbol,
            proportional: 4.0 * DAMPING * BANDWIDTH / denominator / slope * samples_per_symbol,
            integral: 4.0 * BANDWIDTH * BANDWIDTH / denominator / slope * samples_per_symbol,
            last: Complex32::new(0.0, 0.0),
            power: 0.0,
        }
    }

    /// The matched filter output centred at `position` (samples after the start of a window).
    fn filtered(&self, position: f64) -> Complex32 {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss
        )] // The position is inside the history: checked by the caller.
        let (start, phase) = {
            let whole = position.floor();
            (
                whole as usize,
                ((position - whole) * PHASES as f64).round() as usize,
            )
        };
        let filter = &self.bank[phase * self.taps..(phase + 1) * self.taps];
        let value = dot_real_complex(filter, &self.history[start..start + self.taps]);
        Complex32::new(value.re, value.im)
    }

    /// Takes at most `max_block` samples and gives `sink` the symbols they complete.
    pub(super) fn process(&mut self, samples: &[Cf32], mut sink: impl FnMut(Complex32)) {
        self.history.extend_from_slice(samples);
        #[allow(clippy::cast_precision_loss)]
        let end = (self.history.len() - self.taps.min(self.history.len())) as f64;
        while self.position < end {
            let half_way = self.filtered(self.position - self.period / 2.0);
            let symbol = self.filtered(self.position);
            let power = symbol.norm_sqr();
            self.power += (power - self.power) / POWER_SYMBOLS;
            let change = symbol - self.last;
            let error = (change.re * half_way.re + change.im * half_way.im)
                / self.power.max(f32::MIN_POSITIVE);
            let error = f64::from(error.clamp(-2.0, 2.0));
            self.period = (self.period - self.integral * error).clamp(
                self.nominal * (1.0 - MAX_DEVIATION),
                self.nominal * (1.0 + MAX_DEVIATION),
            );
            self.position += self.period - self.proportional * error;
            self.last = symbol;
            sink(symbol);
        }
        // Keep what the next half-way point still needs.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let used =
            ((self.position - self.period).floor().max(0.0) as usize).min(self.history.len());
        self.history.drain(..used);
        #[allow(clippy::cast_precision_loss)]
        {
            self.position -= used as f64;
        }
    }

    /// Symbol rate error against the nominal one.
    pub(super) fn rate_deviation(&self) -> f64 {
        self.nominal / self.period - 1.0
    }

    /// Mean power of the symbols, noise included.
    pub(super) fn power(&self) -> f32 {
        self.power
    }

    pub(super) fn reset(&mut self) {
        self.history.clear();
        self.position = self.nominal;
        self.period = self.nominal;
        self.last = Complex32::new(0.0, 0.0);
        self.power = 0.0;
    }
}
