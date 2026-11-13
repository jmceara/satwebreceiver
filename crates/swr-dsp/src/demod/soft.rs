// SPDX-License-Identifier: GPL-3.0-or-later

//! Soft-symbol quantization: the real part of each symbol to a signed 8-bit value at a fixed scale.
//!
//! A level `L` tracks the mean of `|Re y|` with a first-order recursion of time constant `τ`
//! symbols; each symbol becomes `s = clip(round(Re y · target / L), −127, 127)`. The mean magnitude
//! of the soft symbols is therefore `target` whatever the level upstream; −128 is never produced, so
//! the scale is symmetric. The sign is the sign of the in-phase component: which bit it means is
//! decided after the phase ambiguity is resolved (frame synchronization).

use swr_core::Cf32;

use super::invalid;
use crate::error::DspError;

/// Configuration of a [`SoftQuantizer`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoftConfig {
    /// Mean magnitude of the soft symbols, `[1, 100]`.
    pub target_mean_abs: f32,
    /// Time constant of the level, symbols, at least 1.
    pub time_constant_symbols: f64,
}

/// Soft-symbol quantizer.
#[derive(Clone, Debug)]
pub struct SoftQuantizer {
    target: f32,
    rate: f32,
    level: f32,
    primed: bool,
}

impl SoftQuantizer {
    /// A quantizer.
    ///
    /// # Errors
    ///
    /// `InvalidParameter` outside the ranges of [`SoftConfig`].
    pub fn new(config: &SoftConfig) -> Result<Self, DspError> {
        if !(config.target_mean_abs.is_finite() && (1.0..=100.0).contains(&config.target_mean_abs))
        {
            return Err(invalid("soft_quantizer", "target_mean_abs"));
        }
        let tau = config.time_constant_symbols;
        if !(tau.is_finite() && tau >= 1.0) {
            return Err(invalid("soft_quantizer", "time_constant_symbols"));
        }
        #[allow(clippy::cast_possible_truncation)]
        Ok(Self {
            target: config.target_mean_abs,
            rate: (1.0 - (-1.0 / tau).exp()) as f32,
            level: 0.0,
            primed: false,
        })
    }

    /// Quantizes `symbols` into `output`, which must be at least as long.
    ///
    /// # Errors
    ///
    /// `DestinationTooSmall`: nothing is written and the state is unchanged.
    pub fn process(&mut self, symbols: &[Cf32], output: &mut [i8]) -> Result<(), DspError> {
        if output.len() < symbols.len() {
            return Err(DspError::DestinationTooSmall {
                needed: symbols.len(),
                available: output.len(),
            });
        }
        let mut level = self.level;
        for (y, out) in symbols.iter().zip(output.iter_mut()) {
            let magnitude = y.re.abs();
            if !self.primed {
                level = magnitude;
                self.primed = true;
            }
            level += self.rate * (magnitude - level);
            let value = if level > f32::MIN_POSITIVE {
                (y.re * self.target / level).round().clamp(-127.0, 127.0)
            } else {
                0.0
            };
            #[allow(clippy::cast_possible_truncation)]
            {
                *out = value as i8;
            }
        }
        self.level = level;
        Ok(())
    }

    /// **Estimate:** mean magnitude of the in-phase component of the symbols, in the units of the
    /// input.
    #[must_use]
    pub fn level(&self) -> f32 {
        self.level
    }

    /// Forgets the level.
    pub fn reset(&mut self) {
        self.level = 0.0;
        self.primed = false;
    }
}
