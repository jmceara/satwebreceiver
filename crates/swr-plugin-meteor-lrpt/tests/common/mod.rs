// SPDX-License-Identifier: GPL-3.0-or-later

//! A test-only LRPT transmitter built from the protocol parameter set: transfer frames →
//! Reed-Solomon parity → randomization → (NRZ-M) → convolutional code → soft symbols. Every
//! stream it produces is **synthetic**.

#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss
)]

use std::f64::consts::PI;

use swr_core::Cf32;
use swr_decoder::code::nrzm_encode;
use swr_decoder::correction::CorrectionConfig;
use swr_dsp::demod::testing::{BpskSpec, Rng, qpsk_signal};
use swr_plugin_meteor_lrpt::protocol::{self, LrptMode};

/// Octets of a transfer frame (the corrected block's data).
pub const FRAME_OCTETS: usize = 892;

/// Encoder state carried from one frame to the next.
pub struct Transmitter {
    config: CorrectionConfig,
    nrzm: u8,
    register: u32,
    counter: u32,
}

impl Transmitter {
    pub fn new(mode: &LrptMode) -> Self {
        Self {
            config: protocol::correction_config(mode).unwrap(),
            nrzm: 0,
            register: 0,
            counter: 1000,
        }
    }

    /// A transfer frame: version 1, spacecraft 0, virtual channel 5 and the next counter, then
    /// random octets.
    pub fn next_frame(&mut self, rng: &mut Rng) -> Vec<u8> {
        let mut frame = vec![0u8; FRAME_OCTETS];
        frame[0] = 0x40;
        frame[1] = 5;
        frame[2..5].copy_from_slice(&self.counter.to_be_bytes()[1..]);
        for o in &mut frame[6..] {
            *o = (rng.next_u64() >> 56) as u8;
        }
        self.counter = (self.counter + 1) & 0x00FF_FFFF;
        frame
    }

    /// The coded bits (one per channel symbol, before the sign mapping) of one CADU carrying
    /// `frame`.
    pub fn encode(&mut self, frame: &[u8]) -> Vec<u8> {
        let mut block = vec![0u8; protocol::BLOCK_OCTETS];
        block[..FRAME_OCTETS].copy_from_slice(frame);
        let rs = self.config.reed_solomon.as_ref().unwrap();
        rs.encode(&mut block).unwrap();
        self.config.randomizer.as_ref().unwrap().apply(&mut block);
        let mut bits = protocol::marker_bits();
        for octet in &block {
            bits.extend((0..8).map(|i| (octet >> (7 - i)) & 1));
        }
        if self.config.differential {
            bits = nrzm_encode(&bits, self.nrzm);
            self.nrzm = *bits.last().unwrap();
        }
        let coded = self.config.code.encode(&bits, self.register);
        self.register = self.config.code.state_after(&bits, self.register);
        coded
    }
}

/// `count` frames and their coded bits, in order.
pub fn stream(mode: &LrptMode, count: usize, seed: u64) -> (Vec<Vec<u8>>, Vec<u8>) {
    let mut rng = Rng::new(seed);
    let mut tx = Transmitter::new(mode);
    let mut frames = Vec::new();
    let mut bits = Vec::new();
    for _ in 0..count {
        let frame = tx.next_frame(&mut rng);
        bits.extend(tx.encode(&frame));
        frames.push(frame);
    }
    (frames, bits)
}

/// The channel value of a coded bit: a coded 1 is a negative symbol.
pub fn level(bit: u8) -> f32 {
    if bit == 1 { -1.0 } else { 1.0 }
}

/// Rotates the channel symbols `(i, q)` of a soft stream by `quarter` × 90°.
pub fn rotate(soft: &mut [i8], quarter: u8) {
    for pair in soft.as_chunks_mut::<2>().0 {
        let (i, q) = (pair[0], pair[1]);
        let (a, b) = match quarter % 4 {
            0 => (i, q),
            1 => (q.saturating_neg(), i),
            2 => (i.saturating_neg(), q.saturating_neg()),
            _ => (q, i.saturating_neg()),
        };
        pair[0] = a;
        pair[1] = b;
    }
}

/// The soft stream an offset-QPSK demodulator delivers when its carrier loop settles at
/// `quarter` × 90°: the demodulator delays the in-phase component to re-align the two, which at
/// 90° and 270° is the wrong one, so each pair becomes `(−q[n−1], i[n])` (90°) or
/// `(q[n−1], −i[n])` (270°); at 0° and 180° it is the stream or its negation (task 305).
pub fn offset_phase(soft: &mut [i8], quarter: u8) {
    let mut previous_q = 0i8;
    for pair in soft.as_chunks_mut::<2>().0 {
        let (i, q) = (pair[0], pair[1]);
        let (a, b) = match quarter % 4 {
            0 => (i, q),
            1 => (previous_q.saturating_neg(), i),
            2 => (i.saturating_neg(), q.saturating_neg()),
            _ => (previous_q, i.saturating_neg()),
        };
        previous_q = q;
        pair[0] = a;
        pair[1] = b;
    }
}

/// The IQ of `bits` in `mode` at 2.5 samples per symbol (180 kS/s), carrier offset `offset_hz`
/// growing by `doppler_rate` Hz/s, timing offset 0.3 symbol, `es_n0_db` per component.
pub fn iq(
    mode: &LrptMode,
    bits: &[u8],
    offset_hz: f64,
    doppler_rate: f64,
    es_n0_db: f64,
) -> Vec<Cf32> {
    let fs = 180_000.0;
    let in_phase: Vec<f32> = bits.iter().step_by(2).map(|&b| level(b)).collect();
    let quadrature: Vec<f32> = bits.iter().skip(1).step_by(2).map(|&b| level(b)).collect();
    let spec = BpskSpec {
        samples_per_symbol: fs / mode.symbol_rate,
        roll_off: mode.roll_off,
        timing_offset: 0.3,
        phase: 0.9,
        amplitude: 0.3,
        es_n0_db: Some(es_n0_db),
        ..BpskSpec::default()
    };
    let offset = matches!(
        mode.modulation,
        swr_plugin_meteor_lrpt::protocol::Modulation::Oqpsk
    );
    let mut x = qpsk_signal(&spec, &in_phase, &quadrature, offset, &mut Rng::new(3));
    for (n, v) in x.iter_mut().enumerate() {
        let t = n as f64 / fs;
        let angle = 2.0 * PI * (offset_hz * t + 0.5 * doppler_rate * t * t);
        let (s, c) = angle.sin_cos();
        let (s, c) = (s as f32, c as f32);
        *v = Cf32::new(v.re * c - v.im * s, v.re * s + v.im * c);
    }
    x
}
