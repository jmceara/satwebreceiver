// SPDX-License-Identifier: GPL-3.0-or-later

//! Soft-symbol quantization: the real part of each symbol to a signed 8-bit value at a fixed scale.
//!
//! The symbols are taken in groups of [`GROUP`], counted from the start of the stream. A level `L`
//! tracks the mean of `|Re y|` of each group with a first-order recursion of time constant `τ`
//! symbols; each symbol becomes `s = clip(round(Re y · (target / L)), −127, 127)` with the level
//! the groups before its own gave (the first symbol of a stream seeds it). The mean magnitude of
//! the soft symbols is therefore `target` whatever the level upstream; −128 is never produced, so
//! the scale is symmetric. The sign is the sign of the in-phase component: which bit it means is
//! decided after the phase ambiguity is resolved (frame synchronization).
//!
//! One scale per group (task 239): the division happens once per group instead of once per symbol
//! and the eight symbols of a group are independent. The position in the group is kept across
//! calls and the magnitudes are summed in a fixed order: the output does not depend on how the
//! stream is split into blocks.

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

/// Symbols per level update.
pub const GROUP: usize = crate::simd::GROUP;

/// Soft-symbol quantizer.
#[derive(Clone, Debug)]
pub struct SoftQuantizer {
    target: f32,
    rate: f32,
    level: f32,
    primed: bool,
    /// `target / level` of the current group (0 while the level is 0).
    scale: f32,
    /// Position in the current group.
    index: usize,
    /// `|Re y|` of the symbols of the current group so far.
    magnitudes: [f32; GROUP],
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
        #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
        Ok(Self {
            target: config.target_mean_abs,
            rate: (1.0 - (-(GROUP as f64) / tau).exp()) as f32,
            level: 0.0,
            primed: false,
            scale: 0.0,
            index: 0,
            magnitudes: [0.0; GROUP],
        })
    }

    #[inline]
    fn scale_of(&self, level: f32) -> f32 {
        if level > f32::MIN_POSITIVE {
            self.target / level
        } else {
            0.0
        }
    }

    /// The first symbol of a stream seeds the level.
    #[inline]
    fn prime(&mut self, first: Cf32) {
        if !self.primed {
            self.level = first.re.abs();
            self.scale = self.scale_of(self.level);
            self.primed = true;
        }
    }

    /// Ends a group: the level follows its mean magnitude (summed in a fixed order).
    #[inline]
    fn update(&mut self, m: &[f32; GROUP]) {
        #[allow(clippy::cast_precision_loss)]
        let mean = crate::simd::group_sum(m) * (1.0 / GROUP as f32);
        self.level += self.rate * (mean - self.level);
        self.scale = self.scale_of(self.level);
    }

    /// One symbol of a group taken in pieces.
    #[inline]
    fn one(&mut self, y: Cf32) -> i8 {
        self.prime(y);
        self.magnitudes[self.index] = y.re.abs();
        let out = crate::simd::soft_symbol(y.re, self.scale);
        self.index += 1;
        if self.index == GROUP {
            let magnitudes = self.magnitudes;
            self.update(&magnitudes);
            self.index = 0;
        }
        out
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
        let head = if self.index == 0 {
            0
        } else {
            (GROUP - self.index).min(symbols.len())
        };
        let (symbols_head, symbols_rest) = symbols.split_at(head);
        let (output_head, output_rest) = output[..symbols.len()].split_at_mut(head);
        for (y, out) in symbols_head.iter().zip(output_head) {
            *out = self.one(*y);
        }
        let (groups, tail) = symbols_rest.as_chunks::<GROUP>();
        let (output_groups, output_tail) = output_rest.as_chunks_mut::<GROUP>();
        for (y, out) in groups.iter().zip(output_groups) {
            self.prime(y[0]);
            let magnitudes = crate::simd::soft_group(y, self.scale, out);
            self.update(&magnitudes);
        }
        for (y, out) in tail.iter().zip(output_tail) {
            *out = self.one(*y);
        }
        Ok(())
    }

    /// **Estimate:** mean magnitude of the in-phase component of the symbols, in the units of the
    /// input.
    #[must_use]
    pub fn level(&self) -> f32 {
        self.level
    }

    /// Forgets the level; the next symbol seeds it and starts a group.
    pub fn reset(&mut self) {
        self.level = 0.0;
        self.primed = false;
        self.scale = 0.0;
        self.index = 0;
        self.magnitudes = [0.0; GROUP];
    }
}
