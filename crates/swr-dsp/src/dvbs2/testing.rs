// SPDX-License-Identifier: GPL-3.0-or-later

//! A modulator for tests: bits to frames to samples of a carrier with the defects of a real
//! reception. Never part of the application.

#![allow(
    clippy::unwrap_used,
    clippy::missing_panics_doc,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use std::f32::consts::FRAC_1_SQRT_2;
use std::f64::consts::TAU;

use rustfft::num_complex::Complex32;
use swr_core::Cf32;

use super::physical::{
    Header, PILOT, PILOT_SYMBOL, SLOT, header_symbols, pilot_starts, quarter_turns, scrambling,
};
use crate::demod::testing::{Rng, rrc_pulse};

/// Symbols of a frame. For a mode that is not QPSK the bits are ignored and the symbols are QPSK
/// all the same: only its length and header are right.
#[must_use]
pub fn frame_symbols(header: Header, bits: &[u8]) -> Vec<Complex32> {
    let length = header.symbols().unwrap();
    let turns = scrambling(length - SLOT);
    let data = |b: u8| {
        if b == 0 {
            FRAC_1_SQRT_2
        } else {
            -FRAC_1_SQRT_2
        }
    };
    let slots = (length - SLOT) / SLOT;
    let mut pilots: Vec<usize> = Vec::new();
    if header.pilots && header.modcod != 0 {
        // The pilots push the end of the frame: find the number of slots that gives this length.
        let slots = (1..=slots)
            .rev()
            .find(|s| (s + 1) * SLOT + (s - 1) / 16 * PILOT == length)
            .unwrap();
        pilots.extend(pilot_starts(slots));
    }
    let mut symbols = header_symbols(header).to_vec();
    let mut bits = bits.chunks(2).chain(std::iter::repeat(&[0, 0][..]));
    while symbols.len() < length {
        let at = symbols.len();
        let pilot = pilots.iter().any(|&p| (p..p + PILOT).contains(&at));
        let symbol = if pilot {
            PILOT_SYMBOL
        } else {
            let pair = bits.next().unwrap();
            Complex32::new(data(pair[0]), data(pair[1]))
        };
        symbols.push(quarter_turns(symbol, turns[at - SLOT]));
    }
    symbols
}

/// Defects of the reception.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Channel {
    /// Samples per symbol.
    pub samples_per_symbol: f64,
    /// Roll-off of the pulse.
    pub roll_off: f64,
    /// Signal to noise ratio per symbol, dB; `None` without noise.
    pub es_n0_db: Option<f64>,
    /// Carrier offset, cycles per symbol, and its change per symbol.
    pub offset: f64,
    /// Change of the offset, cycles per symbol per symbol.
    pub drift: f64,
    /// Carrier phase at the start, radians.
    pub phase: f64,
    /// Standard deviation of the change of the carrier phase from symbol to symbol, radians.
    pub phase_noise: f64,
    /// Time of the first symbol, a fraction of a symbol.
    pub delay: f64,
    /// Symbol clock error, a fraction.
    pub clock_error: f64,
    /// The converter inverted the spectrum.
    pub inverted: bool,
    /// Amplitude of the carrier.
    pub amplitude: f64,
    /// Seed of the noise.
    pub seed: u64,
}

impl Default for Channel {
    fn default() -> Self {
        Self {
            samples_per_symbol: 2.32,
            roll_off: 0.2,
            es_n0_db: None,
            offset: 0.0,
            drift: 0.0,
            phase: 0.0,
            phase_noise: 0.0,
            delay: 0.0,
            clock_error: 0.0,
            inverted: false,
            amplitude: 0.1,
            seed: 372,
        }
    }
}

impl Channel {
    /// The samples of the symbols.
    #[must_use]
    pub fn samples(&self, symbols: &[Complex32]) -> Vec<Cf32> {
        const HALF: i64 = 10;
        const RESOLUTION: f64 = 512.0;
        let table: Vec<f32> = (0..=(2 * HALF) as usize * RESOLUTION as usize + 1)
            .map(|i| rrc_pulse(i as f64 / RESOLUTION - HALF as f64, self.roll_off) as f32)
            .collect();
        let mut random = Rng::new(self.seed);
        // The pulse has unit energy per symbol, so a sample carries 1/sps of it and the noise of
        // a sample is N0 whatever the rate.
        let deviation = self.es_n0_db.map_or(0.0, |db| {
            (self.samples_per_symbol / 2.0 / 10_f64.powf(db / 10.0)).sqrt()
        });
        let period = self.samples_per_symbol / (1.0 + self.clock_error);
        let count = (symbols.len() as f64 * period) as usize;
        let mut wander = 0.0;
        (0..count)
            .map(|n| {
                let time = n as f64 / period - self.delay;
                let nearest = time.floor() as i64;
                let mut value = Complex32::new(0.0, 0.0);
                for k in nearest - HALF + 1..=nearest + HALF {
                    if let Some(symbol) = usize::try_from(k).ok().and_then(|k| symbols.get(k)) {
                        let at = (time - k as f64 + HALF as f64) * RESOLUTION;
                        value += symbol * table[at.round() as usize];
                    }
                }
                if self.phase_noise > 0.0 {
                    wander += self.phase_noise / period.sqrt() * random.gaussian();
                }
                let elapsed = n as f64 / self.samples_per_symbol;
                let turns = (self.offset + self.drift / 2.0 * elapsed) * elapsed;
                let (sin, cos) = (TAU * turns + self.phase + wander).sin_cos();
                let mut value = value * Complex32::new(cos as f32, sin as f32);
                if deviation > 0.0 {
                    value.re += (deviation * random.gaussian()) as f32;
                    value.im += (deviation * random.gaussian()) as f32;
                }
                let value = value * self.amplitude as f32;
                let im = if self.inverted { -value.im } else { value.im };
                Cf32::new(value.re, im)
            })
            .collect()
    }
}
