// SPDX-License-Identifier: GPL-3.0-or-later

//! Automatic gain control: the output mean magnitude follows a target.
//!
//! The samples are taken in groups of [`GROUP`], counted from the start of the stream. A level
//! estimate `L` tracks the mean magnitude `m` of each group with a first-order recursion whose rate
//! depends on the direction: `L += a·(m − L)` with `a` the attack coefficient when `m > L` and the
//! decay coefficient otherwise (`a = 1 − e^{−G/(τ·fs)}` for groups of `G` samples). The gain is
//! `target / L`, bounded to `[min_gain, max_gain]`; the gain of a group is the one the groups
//! before it gave (the first sample of a stream seeds the level). With equal attack and decay the
//! estimate is the mean magnitude; the bounds on the two time constants are the bounds on how fast
//! the gain may change.
//!
//! One gain per group (task 239) instead of one per sample: a group is eight independent
//! multiplications and magnitudes, computed with vector instructions ([`crate::simd`]), and the
//! division happens once per group. With time constants of thousands of samples the gain is the
//! same to within its own ripple. The position in the group is kept across calls and the
//! magnitudes of a group are always summed in the same order: the output does not depend on how
//! the stream is split into blocks.

use swr_core::Cf32;

use super::invalid;
use crate::error::DspError;

/// Configuration of an [`Agc`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AgcConfig {
    /// Output mean magnitude, full scale 1.0; in `(0, 1]`.
    pub target: f32,
    /// Time constant when the level rises, seconds.
    pub attack_s: f64,
    /// Time constant when the level falls, seconds.
    pub decay_s: f64,
    /// Smallest gain (linear), above 0.
    pub min_gain: f32,
    /// Largest gain (linear), at least `min_gain`.
    pub max_gain: f32,
}

impl Default for AgcConfig {
    /// Target 1.0, attack and decay 10 ms, gain from −60 dB to +60 dB.
    fn default() -> Self {
        Self {
            target: 1.0,
            attack_s: 0.01,
            decay_s: 0.01,
            min_gain: 1e-3,
            max_gain: 1e3,
        }
    }
}

/// Samples per gain update.
pub const GROUP: usize = crate::simd::GROUP;

/// Automatic gain control on complex samples.
#[derive(Clone, Debug)]
pub struct Agc {
    config: AgcConfig,
    attack: f32,
    decay: f32,
    level: f32,
    primed: bool,
    /// Gain of the current group.
    gain: f32,
    /// Position in the current group.
    index: usize,
    /// Magnitudes of the samples of the current group so far.
    magnitudes: [f32; GROUP],
}

/// Coefficient of the level recursion for one group of [`GROUP`] samples.
fn coefficient(sample_rate: f64, time_constant_s: f64) -> Option<f32> {
    let samples = time_constant_s * sample_rate;
    if !(time_constant_s.is_finite() && samples >= 1.0 && samples.is_finite()) {
        return None;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    Some((1.0 - (-(GROUP as f64) / samples).exp()) as f32)
}

#[inline]
fn magnitude(x: Cf32) -> f32 {
    (x.re * x.re + x.im * x.im).sqrt()
}

impl Agc {
    /// A gain control at `sample_rate` samples per second.
    ///
    /// # Errors
    ///
    /// `InvalidParameter` for a sample rate that is not finite and above 0, a target outside
    /// `(0, 1]`, a time constant shorter than one sample, or gain bounds out of order.
    pub fn new(sample_rate: f64, config: &AgcConfig) -> Result<Self, DspError> {
        if !(sample_rate.is_finite() && sample_rate > 0.0) {
            return Err(invalid("agc", "sample_rate"));
        }
        if !(config.target.is_finite() && config.target > 0.0 && config.target <= 1.0) {
            return Err(invalid("agc", "target"));
        }
        let attack = coefficient(sample_rate, config.attack_s).ok_or(invalid("agc", "attack_s"))?;
        let decay = coefficient(sample_rate, config.decay_s).ok_or(invalid("agc", "decay_s"))?;
        if !(config.min_gain.is_finite()
            && config.max_gain.is_finite()
            && config.min_gain > 0.0
            && config.min_gain <= config.max_gain)
        {
            return Err(invalid("agc", "gain"));
        }
        Ok(Self {
            config: *config,
            attack,
            decay,
            level: 0.0,
            primed: false,
            gain: config.max_gain,
            index: 0,
            magnitudes: [0.0; GROUP],
        })
    }

    /// The gain for the level as it stands.
    #[inline]
    fn gain_of(&self, level: f32) -> f32 {
        if level > 0.0 {
            (self.config.target / level).clamp(self.config.min_gain, self.config.max_gain)
        } else {
            self.config.max_gain
        }
    }

    /// The first sample of a stream seeds the level.
    #[inline]
    fn prime(&mut self, first: Cf32) {
        if !self.primed {
            self.level = magnitude(first);
            self.gain = self.gain_of(self.level);
            self.primed = true;
        }
    }

    /// Ends a group: the level follows its mean magnitude, and the gain of the next group
    /// follows the level. The magnitudes are summed in a fixed order.
    #[inline]
    fn update(&mut self, m: &[f32; GROUP]) {
        #[allow(clippy::cast_precision_loss)]
        let mean = crate::simd::group_sum(m) * (1.0 / GROUP as f32);
        let rate = if mean > self.level {
            self.attack
        } else {
            self.decay
        };
        self.level += rate * (mean - self.level);
        self.gain = self.gain_of(self.level);
    }

    /// One sample of a group taken in pieces.
    #[inline]
    fn one(&mut self, x: Cf32) -> Cf32 {
        self.prime(x);
        self.magnitudes[self.index] = magnitude(x);
        let y = Cf32::new(x.re * self.gain, x.im * self.gain);
        self.index += 1;
        if self.index == GROUP {
            let magnitudes = self.magnitudes;
            self.update(&magnitudes);
            self.index = 0;
        }
        y
    }

    /// A whole group: eight independent samples ([`crate::simd::gain_group`]), then one update.
    #[inline]
    fn group(&mut self, x: &[Cf32; GROUP], y: &mut [Cf32; GROUP]) {
        self.prime(x[0]);
        let magnitudes = crate::simd::gain_group(x, self.gain, y);
        self.update(&magnitudes);
    }

    /// Applies the gain in place.
    pub fn process(&mut self, samples: &mut [Cf32]) {
        let head = if self.index == 0 {
            0
        } else {
            (GROUP - self.index).min(samples.len())
        };
        let (head, rest) = samples.split_at_mut(head);
        for x in head {
            *x = self.one(*x);
        }
        let (groups, tail) = rest.as_chunks_mut::<GROUP>();
        for group in groups {
            let x = *group;
            self.group(&x, group);
        }
        for x in tail {
            *x = self.one(*x);
        }
    }

    /// Applies the gain from `input` into `output`, which must be at least as long.
    ///
    /// # Errors
    ///
    /// `DestinationTooSmall`: nothing is written and the state is unchanged.
    pub fn process_into(&mut self, input: &[Cf32], output: &mut [Cf32]) -> Result<(), DspError> {
        if output.len() < input.len() {
            return Err(DspError::DestinationTooSmall {
                needed: input.len(),
                available: output.len(),
            });
        }
        let head = if self.index == 0 {
            0
        } else {
            (GROUP - self.index).min(input.len())
        };
        let (input_head, input_rest) = input.split_at(head);
        let (output_head, output_rest) = output[..input.len()].split_at_mut(head);
        for (x, y) in input_head.iter().zip(output_head) {
            *y = self.one(*x);
        }
        let (groups, tail) = input_rest.as_chunks::<GROUP>();
        let (output_groups, output_tail) = output_rest.as_chunks_mut::<GROUP>();
        for (x, y) in groups.iter().zip(output_groups) {
            self.group(x, y);
        }
        for (x, y) in tail.iter().zip(output_tail) {
            *y = self.one(*x);
        }
        Ok(())
    }

    /// **Estimate:** the input level (mean magnitude, full scale 1.0) as last tracked; 0 before
    /// the first sample.
    #[must_use]
    pub fn level(&self) -> f32 {
        self.level
    }

    /// The gain of the current group (linear).
    #[must_use]
    pub fn gain(&self) -> f32 {
        if self.primed {
            self.gain
        } else {
            self.config.max_gain
        }
    }

    /// Forgets the level; the next sample seeds it and starts a group.
    pub fn reset(&mut self) {
        self.level = 0.0;
        self.primed = false;
        self.gain = self.config.max_gain;
        self.index = 0;
        self.magnitudes = [0.0; GROUP];
    }
}
