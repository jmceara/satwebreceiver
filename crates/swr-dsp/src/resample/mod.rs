// SPDX-License-Identifier: GPL-3.0-or-later

//! Resampling (task 063): a rational polyphase resampler (`L/M`), an arbitrary-ratio resampler
//! (polyphase bank with linear interpolation between branches), and a rate planner whose plan runs
//! as a chain that also updates block metadata.
//!
//! Both resamplers share the same streaming form: after each input sample is pushed, every output
//! whose time falls between that sample and the next is computed from the last `K` inputs with the
//! branch of its fractional position. Time is kept in exact integers (rational) or in 24.40 fixed
//! point (arbitrary), so the output count over a long run is exact for a rational ratio and drifts by
//! less than `2^-41` input samples per output for an arbitrary one.
//!
//! Conventions and measurements: `docs/modules/swr-dsp.md#resampling`.

mod plan;

use swr_core::Cf32;

use crate::error::DspError;
use crate::filter::design::{LowpassSpec, MAX_PROTOTYPE_TAPS, lowpass_prototype};
use crate::filter::{MAX_TAPS, SampleWindow, Tap};

pub use plan::{RatePlan, ResamplerChain, Stage, plan};

/// Branches of the arbitrary-ratio filter bank.
pub const ARBITRARY_BRANCHES: usize = 64;

/// Largest interpolation or decimation factor of the rational resampler (after reduction).
pub const MAX_RATIONAL_FACTOR: u32 = 1024;

/// Fraction bits of the arbitrary resampler's time accumulator.
const FRAC_BITS: u32 = 40;
const ONE: u64 = 1 << FRAC_BITS;
/// Bits of the fractional time that select the branch; the rest is the interpolation weight.
const BRANCH_BITS: u32 = ARBITRARY_BRANCHES.trailing_zeros();
const MU_BITS: u32 = FRAC_BITS - BRANCH_BITS;

fn invalid(parameter: &'static str) -> DspError {
    DspError::InvalidParameter {
        block: "resampler",
        parameter,
    }
}

const fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

/// Anti-alias and anti-image design shared by the resamplers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResamplerSpec {
    /// Stopband attenuation in dB (images and aliases), 21 to 150.
    pub attenuation_db: f64,
    /// Passband edge as a fraction of the Nyquist frequency of the lower of the two rates, in
    /// `(0, 1)`; the stopband starts at that Nyquist frequency (see `transition_aliasing`).
    pub passband_fraction: f64,
    /// When `true`, the stopband starts at `lower rate − passband edge` instead of the Nyquist
    /// frequency of the lower rate: aliases (or images) may fall into the transition band, never
    /// into the passband. The same rule as the planner's integer decimation stages; for a signal
    /// whose band ends at the passband edge and whose consumer removes the rest (a demodulator
    /// followed by its matched filter). The filter is about half as long at the default fraction.
    pub transition_aliasing: bool,
}

impl Default for ResamplerSpec {
    /// 60 dB, 80 % of the lower Nyquist frequency, stopband from that Nyquist frequency.
    fn default() -> Self {
        Self {
            attenuation_db: 60.0,
            passband_fraction: 0.8,
            transition_aliasing: false,
        }
    }
}

/// Polyphase branches of a prototype designed at `branches` times the input rate, each reversed for
/// the dot product, scaled by `branches` (unit DC gain), padded to `width` taps.
fn branches(
    spec: &ResamplerSpec,
    branches: usize,
    lower_rate_ratio: f64,
    extra_branch: bool,
) -> Result<(Vec<Vec<f32>>, usize, f64), DspError> {
    if !(spec.passband_fraction.is_finite()
        && spec.passband_fraction > 0.0
        && spec.passband_fraction < 1.0)
    {
        return Err(invalid("passband_fraction"));
    }
    // Rates normalized to the input rate 1; the prototype runs at `branches`.
    #[allow(clippy::cast_precision_loss)]
    let high = branches as f64;
    let lower = lower_rate_ratio.min(1.0);
    let passband = lower / 2.0 * spec.passband_fraction;
    let stopband = if spec.transition_aliasing {
        lower - passband
    } else {
        lower / 2.0
    };
    let prototype = lowpass_prototype(
        &LowpassSpec {
            sample_rate: high,
            passband_hz: passband,
            transition_hz: stopband - passband,
            attenuation_db: spec.attenuation_db,
        },
        MAX_PROTOTYPE_TAPS,
    )?;
    // Taps per branch; one more when the bank has the extra branch (shifted branch 0).
    // Rounded up to a multiple of 4 (the step of the SIMD dot product): the added taps are zeros
    // on the oldest samples.
    let width =
        (prototype.len().div_ceil(branches) + usize::from(extra_branch)).next_multiple_of(4);
    if width > MAX_TAPS {
        return Err(invalid("attenuation_db"));
    }
    let count = branches + usize::from(extra_branch);
    let bank = (0..count)
        .map(|b| {
            let mut taps: Vec<f32> = (0..width)
                .map(|k| {
                    #[allow(clippy::cast_possible_truncation)]
                    prototype
                        .get(b + k * branches)
                        .map_or(0.0, |&h| (h * high) as f32)
                })
                .collect();
            taps.reverse();
            taps
        })
        .collect();
    #[allow(clippy::cast_precision_loss)]
    let delay = (prototype.len() - 1) as f64 / 2.0 / high;
    Ok((bank, width, delay))
}

/// Rational polyphase resampler: output rate = input rate × `L / M`.
#[derive(Clone, Debug)]
pub struct RationalResampler {
    interpolation: u32,
    decimation: u32,
    /// Group delay in input samples.
    delay: f64,
    /// The branches in the order the outputs use them: output `k` (from a fresh start) uses
    /// branch `(k·M) mod L`, stored at slot `k mod L`. Consecutive outputs read consecutive
    /// memory, so a bank larger than the data cache is streamed in order instead of visited with
    /// a stride of `M mod L` branches.
    ordered: Vec<f32>,
    line: SampleWindow,
    width: usize,
    /// High-rate offset (in `1/L` input samples) of the next output from the newest input.
    phase: u64,
    /// Slot of the next output in `ordered`.
    slot: usize,
    /// Inputs between the output of each slot and the next output: `⌊((s·M mod L) + M) / L⌋`.
    advance: Vec<u16>,
}

impl RationalResampler {
    /// A resampler by `interpolation / decimation` (reduced by their common divisor; each at most
    /// [`MAX_RATIONAL_FACTOR`] after reduction).
    ///
    /// # Errors
    ///
    /// `InvalidParameter` for a factor of 0 or too large, or a design that needs more than
    /// [`MAX_TAPS`] taps per branch.
    pub fn new(
        interpolation: u32,
        decimation: u32,
        spec: &ResamplerSpec,
    ) -> Result<Self, DspError> {
        if interpolation == 0 || decimation == 0 {
            return Err(invalid("factor"));
        }
        let divisor = gcd(u64::from(interpolation), u64::from(decimation));
        #[allow(clippy::cast_possible_truncation)] // divisor divides both u32 values
        let (l, m) = (interpolation / divisor as u32, decimation / divisor as u32);
        if l > MAX_RATIONAL_FACTOR || m > MAX_RATIONAL_FACTOR {
            return Err(invalid("factor"));
        }
        let (bank, width, delay) = branches(spec, l as usize, f64::from(l) / f64::from(m), false)?;
        let ordered = (0..u64::from(l))
            .flat_map(|k| {
                #[allow(clippy::cast_possible_truncation)] // < L ≤ MAX_RATIONAL_FACTOR
                let branch = ((k * u64::from(m)) % u64::from(l)) as usize;
                bank[branch].iter().copied()
            })
            .collect();
        let advance = (0..u64::from(l))
            .map(|k| {
                let phase = (k * u64::from(m)) % u64::from(l);
                // ≤ (L − 1 + M) / L ≤ M ≤ MAX_RATIONAL_FACTOR
                u16::try_from((phase + u64::from(m)) / u64::from(l)).unwrap_or(u16::MAX)
            })
            .collect();
        Ok(Self {
            interpolation: l,
            decimation: m,
            delay,
            ordered,
            advance,
            line: SampleWindow::new(width),
            width,
            phase: 0,
            slot: 0,
        })
    }

    /// Reduced factors `(L, M)`.
    #[must_use]
    pub fn factors(&self) -> (u32, u32) {
        (self.interpolation, self.decimation)
    }

    /// Taps per branch.
    #[must_use]
    pub fn taps_per_branch(&self) -> usize {
        self.width
    }

    /// Group delay in input samples (`(N − 1) / 2 / L` for a prototype of `N` taps).
    #[must_use]
    pub fn delay_input_samples(&self) -> f64 {
        self.delay
    }

    /// Outputs that `input_len` more inputs produce: exact.
    #[must_use]
    pub fn outputs_for(&self, input_len: usize) -> usize {
        let span = input_len as u64 * u64::from(self.interpolation);
        if span <= self.phase {
            0
        } else {
            let count = (span - self.phase).div_ceil(u64::from(self.decimation));
            usize::try_from(count).unwrap_or(usize::MAX)
        }
    }

    /// Resamples `input` into `output`; returns the number of outputs ([`Self::outputs_for`]).
    /// Allocates nothing.
    ///
    /// # Errors
    ///
    /// `DestinationTooSmall` when `output` cannot hold them; the state is unchanged.
    pub fn process(&mut self, input: &[Cf32], output: &mut [Cf32]) -> Result<usize, DspError> {
        let needed = self.outputs_for(input.len());
        if output.len() < needed {
            return Err(DspError::DestinationTooSmall {
                needed,
                available: output.len(),
            });
        }
        let l = u64::from(self.interpolation);
        let m = u64::from(self.decimation);
        let mut written = 0;
        let mut slot = self.slot;
        // Inputs before the one the next output follows (0: the next input).
        #[allow(clippy::cast_possible_truncation)] // < M ≤ MAX_RATIONAL_FACTOR
        let mut position = (self.phase / l) as usize;
        let (ordered, advance, width) = (&self.ordered, &self.advance, self.width);
        // A loop over the outputs: each takes its window and its branch, then moves by the
        // advance of its slot. No branch depends on the data pattern of outputs per input.
        self.line.pieces(input, |_, re, im, len| {
            while position < len {
                let taps = &ordered[slot * width..(slot + 1) * width];
                output[written] = f32::dot(
                    taps,
                    &re[position..position + width],
                    &im[position..position + width],
                );
                written += 1;
                position += usize::from(advance[slot]);
                slot += 1;
                if slot == advance.len() {
                    slot = 0;
                }
            }
            position -= len;
        });
        self.slot = slot;
        self.phase = position as u64 * l + (slot as u64 * m) % l;
        Ok(written)
    }

    /// Clears the history and the phase (a new stream).
    pub fn reset(&mut self) {
        self.line.reset();
        self.phase = 0;
        self.slot = 0;
    }
}

/// Arbitrary-ratio resampler: a bank of [`ARBITRARY_BRANCHES`] polyphase branches with linear
/// interpolation between the two branches around each output time.
#[derive(Clone, Debug)]
pub struct ArbitraryResampler {
    ratio: f64,
    /// Group delay in input samples.
    delay: f64,
    /// Input samples per output, 24.40 fixed point.
    step: u64,
    bank: Vec<Vec<f32>>,
    line: SampleWindow,
    width: usize,
    /// Offset of the next output from the newest input, 24.40 fixed point.
    position: u64,
}

impl ArbitraryResampler {
    /// A resampler by `ratio` = output rate / input rate, in `[1/4096, 64]`.
    ///
    /// # Errors
    ///
    /// `InvalidParameter` for a ratio out of range or a design too long.
    pub fn new(ratio: f64, spec: &ResamplerSpec) -> Result<Self, DspError> {
        if !(ratio.is_finite() && (1.0 / 4096.0..=64.0).contains(&ratio)) {
            return Err(invalid("ratio"));
        }
        #[allow(clippy::cast_precision_loss)]
        let one = ONE as f64;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // ≤ 4096 · 2^40
        let step = (one / ratio).round() as u64;
        let (bank, width, delay) = branches(spec, ARBITRARY_BRANCHES, ratio, true)?;
        Ok(Self {
            ratio,
            delay,
            step,
            bank,
            line: SampleWindow::new(width),
            width,
            position: 0,
        })
    }

    /// Requested ratio.
    #[must_use]
    pub fn ratio(&self) -> f64 {
        self.ratio
    }

    /// Ratio actually applied after quantization of the step to `2^-40` input samples.
    #[must_use]
    pub fn applied_ratio(&self) -> f64 {
        #[allow(clippy::cast_precision_loss)]
        let ratio = ONE as f64 / self.step as f64;
        ratio
    }

    /// Taps per branch.
    #[must_use]
    pub fn taps_per_branch(&self) -> usize {
        self.width
    }

    /// Group delay in input samples.
    #[must_use]
    pub fn delay_input_samples(&self) -> f64 {
        self.delay
    }

    /// Outputs that `input_len` more inputs produce: exact for the quantized ratio.
    #[must_use]
    pub fn outputs_for(&self, input_len: usize) -> usize {
        let span = u128::from(input_len as u64) * u128::from(ONE);
        let position = u128::from(self.position);
        if span <= position {
            0
        } else {
            let count = (span - position).div_ceil(u128::from(self.step));
            usize::try_from(count).unwrap_or(usize::MAX)
        }
    }

    /// Resamples `input` into `output`; returns the number of outputs ([`Self::outputs_for`]).
    /// Allocates nothing.
    ///
    /// # Errors
    ///
    /// `DestinationTooSmall` when `output` cannot hold them; the state is unchanged.
    pub fn process(&mut self, input: &[Cf32], output: &mut [Cf32]) -> Result<usize, DspError> {
        let needed = self.outputs_for(input.len());
        if output.len() < needed {
            return Err(DspError::DestinationTooSmall {
                needed,
                available: output.len(),
            });
        }
        #[allow(clippy::cast_precision_loss)]
        let mu_scale = 1.0 / (1u64 << MU_BITS) as f32;
        let mut written = 0;
        let (step, mut position) = (self.step, self.position);
        let bank = &self.bank;
        self.line.run(input, |_, re, im| {
            while position < ONE {
                #[allow(clippy::cast_possible_truncation)] // position < 2^40: branch < 64
                let branch = (position >> MU_BITS) as usize;
                #[allow(clippy::cast_precision_loss)]
                let mu = (position & ((1 << MU_BITS) - 1)) as f32 * mu_scale;
                let a = f32::dot(&bank[branch], re, im);
                let b = f32::dot(&bank[branch + 1], re, im);
                output[written] = Cf32::new(a.re + mu * (b.re - a.re), a.im + mu * (b.im - a.im));
                written += 1;
                position += step;
            }
            position -= ONE;
        });
        self.position = position;
        Ok(written)
    }

    /// Clears the history and the position (a new stream).
    pub fn reset(&mut self) {
        self.line.reset();
        self.position = 0;
    }
}

#[cfg(test)]
mod tests;
