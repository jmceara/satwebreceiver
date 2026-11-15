// SPDX-License-Identifier: GPL-3.0-or-later

//! Automatic gain control: the output mean magnitude follows a target.
//!
//! A level estimate `L` tracks the input magnitude `|x|` with a first-order recursion whose rate
//! depends on the direction: `L += a·(|x| − L)` with `a` the attack coefficient when `|x| > L` and
//! the decay coefficient otherwise (`a = 1 − e^{−1/(τ·fs)}`). The gain is `target / L`, bounded to
//! `[min_gain, max_gain]`, and is applied to the sample that updated it. With equal attack and decay
//! the estimate is the mean magnitude; the bounds on the two time constants are the bounds on how
//! fast the gain may change.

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

/// Automatic gain control on complex samples.
#[derive(Clone, Debug)]
pub struct Agc {
    config: AgcConfig,
    attack: f32,
    decay: f32,
    level: f32,
    primed: bool,
}

fn coefficient(sample_rate: f64, time_constant_s: f64) -> Option<f32> {
    let samples = time_constant_s * sample_rate;
    if !(time_constant_s.is_finite() && samples >= 1.0 && samples.is_finite()) {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)]
    Some((1.0 - (-1.0 / samples).exp()) as f32)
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
        })
    }

    /// Applies the gain in place.
    pub fn process(&mut self, samples: &mut [Cf32]) {
        let AgcConfig {
            target,
            min_gain,
            max_gain,
            ..
        } = self.config;
        let (attack, decay) = (self.attack, self.decay);
        let mut level = self.level;
        if !self.primed
            && let Some(first) = samples.first()
        {
            level = (first.re * first.re + first.im * first.im).sqrt();
            self.primed = true;
        }
        for x in samples.iter_mut() {
            let magnitude = (x.re * x.re + x.im * x.im).sqrt();
            let rate = if magnitude > level { attack } else { decay };
            level += rate * (magnitude - level);
            let gain = if level > 0.0 {
                (target / level).clamp(min_gain, max_gain)
            } else {
                max_gain
            };
            x.re *= gain;
            x.im *= gain;
        }
        self.level = level;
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
        let out = &mut output[..input.len()];
        out.copy_from_slice(input);
        self.process(out);
        Ok(())
    }

    /// **Estimate:** the input level (mean magnitude, full scale 1.0) as last tracked; 0 before
    /// the first sample.
    #[must_use]
    pub fn level(&self) -> f32 {
        self.level
    }

    /// The gain applied to the last sample (linear).
    #[must_use]
    pub fn gain(&self) -> f32 {
        if self.level > 0.0 {
            (self.config.target / self.level).clamp(self.config.min_gain, self.config.max_gain)
        } else {
            self.config.max_gain
        }
    }

    /// Forgets the level; the next sample seeds it.
    pub fn reset(&mut self) {
        self.level = 0.0;
        self.primed = false;
    }
}
