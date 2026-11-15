// SPDX-License-Identifier: GPL-3.0-or-later

//! Soft-decision Viterbi decoding of a convolutional code of rate `1/n` (task 080). Generic: the
//! code (constraint length, polynomials, output inversion) is a [`ConvolutionalCode`], with the
//! conventions of [`crate::code`]. Maximum-likelihood over a whole block: the decoder keeps one
//! decision word per state group and input bit for the longest block it was built for and traces
//! back once from the end, so the result does not depend on a traceback depth.
//!
//! Soft symbols are `i8`, one per coded bit; a coded 1 is a negative value, a coded 0 a positive
//! one, 0 carries no information (erasure). The path metric is the correlation of the symbols with
//! the expected signs.
//!
//! Two forms of the add-compare-select step give the same decisions, bit for bit:
//!
//! - **Reference:** `i32` metrics, one butterfly at a time, the branch metric of each transition
//!   read from a table. Used for the codes the other form does not cover, and as the reference of
//!   its tests.
//! - **Lanes** (task 239): `i16` metrics, eight butterflies at a time in fixed-size arrays that the
//!   compiler turns into vector instructions (NEON on ARM64, SSE2 on `x86_64`; no `unsafe`). It
//!   needs a code whose polynomials all tap the newest and the oldest register bit (every code in
//!   common use, the CCSDS rate 1/2 code among them): the four branch metrics of a butterfly are
//!   then `+m, −m, −m, +m`, with `m = Σ ±symbol` computed for eight butterflies with one multiply
//!   per symbol. The metrics are renormalized every [`LANE_RENORMALIZE`] steps; the bounds that
//!   keep them inside `i16` are checked at construction ([`Lanes::new`]).

use crate::acs::{self, GROUP, RENORMALIZE as LANE_RENORMALIZE, Signs};
use crate::code::ConvolutionalCode;
use crate::error::DecoderError;

/// Largest constraint length the decoder accepts (`2^(K−1)` states, decision words per bit grow
/// with it).
pub const MAX_CONSTRAINT: u32 = 10;

/// Encoder register state at the start or the end of a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boundary {
    /// Unknown: every state equally likely at the start; the best one at the end.
    Unknown,
    /// Known register state (the previous `K−1` input bits, newest in bit 0).
    Known(u32),
}

/// Outcome of decoding one block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViterbiResult {
    /// Bits decoded (`symbols / n`).
    pub bits: usize,
    /// Channel symbols whose hard decision differs from the re-encoded decoded path: the errors
    /// the decoder corrected, an estimate of the channel errors (a 0 symbol counts as a 0 bit).
    pub corrected_symbols: u32,
    /// Encoder register state after the last decoded bit.
    pub end_state: u32,
}

/// A Viterbi decoder for blocks of at most `max_bits` input bits.
#[derive(Clone, Debug)]
pub struct ViterbiDecoder {
    code: ConvolutionalCode,
    n: usize,
    states: usize,
    /// Per butterfly `p`: output indices of the registers into `2p` from `p` and from `p + half`,
    /// then into `2p + 1` from both.
    butterflies: Vec<[u8; 4]>,
    metrics: Vec<i32>,
    next: Vec<i32>,
    decisions: Vec<u64>,
    words: usize,
    max_bits: usize,
    /// Per polynomial: the register bits it taps (bit `b`: the input bit `b` steps back) and
    /// whether its output is inverted.
    taps: Vec<(u32, bool)>,
    /// The lane form of the step, when the code allows it.
    lanes: Option<Lanes>,
}

/// Largest magnitude of a soft symbol in the branch metric (`i8::MIN` counts as 128).
const SYMBOL_MAX: i32 = 128;

/// State of the lane form: `i16` path metrics and one decision bit per state and step (bit
/// `s mod 8` of octet `s / 8` of the step: state `s` came from its high predecessor).
#[derive(Clone, Debug)]
struct Lanes {
    /// Per group of [`GROUP`] butterflies, per polynomial (4 slots, unused ones 0), per butterfly:
    /// +1 when the transition `p → 2p` outputs a 0 on that polynomial, −1 when it outputs a 1.
    signs: Vec<Signs>,
    metrics: Vec<i16>,
    next: Vec<i16>,
    decisions: Vec<u8>,
    /// Decision octets per step (`states / 8`).
    octets: usize,
    /// Metric of the states excluded by a known start.
    excluded: i16,
}

impl Lanes {
    /// The lane form for a code of `states` states and `n` outputs with the given butterfly
    /// output indices, or `None` when the code does not have the symmetry it needs, has fewer than
    /// 16 states, or its metrics could leave `i16`.
    ///
    /// Bounds: a branch metric is at most `g = n · 128` in magnitude; two survivors differ by at
    /// most `s = 2 · (K − 1) · g` (they merge within `K − 1` steps); an excluded start state is
    /// given `−e` with `e = s + g`, which a path from the known state always beats, exactly as in
    /// the reference form. After a renormalization the metrics lie in `[−(e + s), 0]` and move by at
    /// most `LANE_RENORMALIZE · g` before the next one.
    fn new(states: usize, n: usize, butterflies: &[[u8; 4]], max_bits: usize) -> Option<Self> {
        let half = states / 2;
        if half < GROUP || !half.is_multiple_of(GROUP) {
            return None;
        }
        let all = (1u8 << n) - 1;
        let symmetric = butterflies
            .iter()
            .all(|b| b[1] == b[0] ^ all && b[2] == b[0] ^ all && b[3] == b[0]);
        if !symmetric {
            return None;
        }
        let k = i32::try_from(states.trailing_zeros()).ok()? + 1;
        let g = i32::try_from(n).ok()? * SYMBOL_MAX;
        let spread = 2 * (k - 1) * g;
        let excluded = spread + g;
        let growth = i32::try_from(LANE_RENORMALIZE).ok()? * g;
        if excluded + spread + growth > i32::from(i16::MAX) {
            return None;
        }
        let signs = butterflies
            .chunks(GROUP)
            .map(|group| {
                let mut signs = [[0i16; GROUP]; 4];
                for (i, b) in group.iter().enumerate() {
                    for (p, slot) in signs.iter_mut().enumerate().take(n) {
                        slot[i] = if (b[0] >> (n - 1 - p)) & 1 == 1 {
                            -1
                        } else {
                            1
                        };
                    }
                }
                signs
            })
            .collect();
        let octets = states / 8;
        Some(Self {
            signs,
            metrics: vec![0; states],
            next: vec![0; states],
            decisions: vec![0; octets * max_bits],
            octets,
            excluded: i16::try_from(-excluded).ok()?,
        })
    }

    /// Runs every step of `symbols` (`n` per step) from the start metrics already set.
    fn run(&mut self, symbols: &[i8], n: usize) {
        if let (Ok(metrics), Ok(signs)) = (
            <&mut [i16; 64]>::try_from(self.metrics.as_mut_slice()),
            <&[Signs; 4]>::try_from(self.signs.as_slice()),
        ) {
            acs::block64(symbols, n, signs, metrics, &mut self.decisions);
            return;
        }
        for (step, (group, taken)) in symbols
            .chunks_exact(n)
            .zip(self.decisions.chunks_exact_mut(self.octets))
            .enumerate()
        {
            acs::step(&self.metrics, &mut self.next, &self.signs, group, taken);
            std::mem::swap(&mut self.metrics, &mut self.next);
            if step % LANE_RENORMALIZE == LANE_RENORMALIZE - 1 {
                acs::renormalize(&mut self.metrics);
            }
        }
    }

    /// Follows the decisions back from `end_state` over `bits` steps, writing the decoded bits
    /// into `out` (cleared by the caller is not needed: every octet is written); returns the
    /// state before the first step.
    fn trace_back(&self, bits: usize, end_state: usize, out: &mut [u8]) -> usize {
        let half = self.metrics.len() / 2;
        let mut state = end_state;
        let mut octet = 0u8;
        for step in (0..bits).rev() {
            // The decoded bit of a step is the newest bit of the state it leads to.
            #[allow(clippy::cast_possible_truncation)]
            {
                octet |= ((state & 1) as u8) << (7 - step % 8);
            }
            if step % 8 == 0 {
                out[step / 8] = octet;
                octet = 0;
            }
            let from_high = if let Some(word) = self
                .decisions
                .get(step * 8..step * 8 + 8)
                .filter(|_| self.octets == 8)
                .and_then(|w| <[u8; 8]>::try_from(w).ok())
            {
                // 64 states: the whole step is one word, read before the state is known.
                (u64::from_le_bytes(word) >> state) & 1 == 1
            } else {
                (self.decisions[step * self.octets + state / 8] >> (state % 8)) & 1 == 1
            };
            state = (state >> 1) | if from_high { half } else { 0 };
        }
        state
    }
}

/// Steps between two renormalizations of the path metrics of the reference form (the largest
/// growth per step is `n × 128`; `i32` holds far more than this many steps).
const RENORMALIZE: usize = 1024;
/// Metric of the states excluded by a known start in the reference form.
const EXCLUDED: i32 = -(1 << 24);

/// The state of the best metric; the lowest one among equals.
fn best_state<M: Ord + Copy>(metrics: &[M]) -> usize {
    metrics
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(&a.0)))
        .map_or(0, |(i, _)| i)
}

impl ViterbiDecoder {
    /// A decoder of `code` for blocks of at most `max_bits` input bits (allocates its working
    /// memory here, never afterwards).
    ///
    /// # Errors
    ///
    /// `InvalidParameter` for a constraint length above [`MAX_CONSTRAINT`] or `max_bits` 0 or above
    /// 2²⁰.
    pub fn new(code: &ConvolutionalCode, max_bits: usize) -> Result<Self, DecoderError> {
        let k = code.constraint();
        if k > MAX_CONSTRAINT {
            return Err(DecoderError::invalid("viterbi", "constraint"));
        }
        if max_bits == 0 || max_bits > 1 << 20 {
            return Err(DecoderError::invalid("viterbi", "max_bits"));
        }
        let n = code.rate_inverse();
        let states = 1usize << (k - 1);
        let words = states.div_ceil(64);
        // Output index (bit `n−1−p` = output of polynomial `p`) of each `K`-bit register value.
        let outputs = (0..(1u32 << k))
            .map(|register| {
                code.outputs_of(register)
                    .iter()
                    .fold(0u8, |acc, &bit| (acc << 1) | bit)
            })
            .collect::<Vec<u8>>();
        let butterflies = (0..states / 2)
            .map(|p| {
                let (s0, s1) = (2 * p, 2 * p + 1);
                [
                    outputs[s0],
                    outputs[s0 | states],
                    outputs[s1],
                    outputs[s1 | states],
                ]
            })
            .collect();
        let butterflies: Vec<[u8; 4]> = butterflies;
        // The outputs are linear in the register: polynomial `p` (output bit `n − 1 − p`) taps
        // the register bits whose value alone changes its output, and is inverted when the empty
        // register outputs a 1.
        let taps = (0..n)
            .map(|p| {
                let bit = |register: usize| (outputs[register] >> (n - 1 - p)) & 1;
                let mask = (0..k).fold(0u32, |mask, b| {
                    mask | (u32::from(bit(1 << b) != bit(0)) << b)
                });
                (mask, bit(0) == 1)
            })
            .collect();
        let lanes = Lanes::new(states, n, &butterflies, max_bits);
        // The reference form keeps its working memory only when it is the one that runs.
        let reference_bits = if lanes.is_some() { 0 } else { max_bits };
        Ok(Self {
            code: code.clone(),
            n,
            states,
            butterflies,
            metrics: vec![0; states],
            next: vec![0; states],
            decisions: vec![0; words * reference_bits],
            words,
            max_bits,
            taps,
            lanes,
        })
    }

    /// As [`ViterbiDecoder::new`], always with the reference form of the step (for comparisons).
    ///
    /// # Errors
    ///
    /// As [`ViterbiDecoder::new`].
    pub fn reference(code: &ConvolutionalCode, max_bits: usize) -> Result<Self, DecoderError> {
        let mut decoder = Self::new(code, max_bits)?;
        if decoder.lanes.take().is_some() {
            decoder.decisions = vec![0; decoder.words * max_bits];
        }
        Ok(decoder)
    }

    /// Whether the lane form of the step is in use (the code allows it).
    #[must_use]
    pub fn uses_lanes(&self) -> bool {
        self.lanes.is_some()
    }

    /// The code decoded.
    #[must_use]
    pub fn code(&self) -> &ConvolutionalCode {
        &self.code
    }

    /// Longest block, in input bits.
    #[must_use]
    pub fn max_bits(&self) -> usize {
        self.max_bits
    }

    /// Decodes `symbols` (`n` per bit; a trailing incomplete group is ignored) into `out`, packed
    /// most significant bit first (bit `i` of the block is bit `7 − i mod 8` of octet `i / 8`;
    /// the unused bits of the last octet are 0). `start` and `end` constrain the register state
    /// at the boundaries.
    ///
    /// # Errors
    ///
    /// `InvalidParameter` when the block is longer than `max_bits`, `out` is shorter than the
    /// packed bits, or a known state does not fit the register.
    pub fn decode(
        &mut self,
        symbols: &[i8],
        start: Boundary,
        end: Boundary,
        out: &mut [u8],
    ) -> Result<ViterbiResult, DecoderError> {
        let bits = symbols.len() / self.n;
        let state_mask = u32::try_from(self.states - 1).unwrap_or(u32::MAX);
        if bits > self.max_bits {
            return Err(DecoderError::invalid("viterbi", "symbols"));
        }
        if out.len() < bits.div_ceil(8) {
            return Err(DecoderError::invalid("viterbi", "out"));
        }
        for boundary in [start, end] {
            if let Boundary::Known(s) = boundary
                && s > state_mask
            {
                return Err(DecoderError::invalid("viterbi", "state"));
            }
        }
        let half = self.states >> 1;
        out[..bits.div_ceil(8)].fill(0);
        let (state, end_state) = if let Some(lanes) = &mut self.lanes {
            match start {
                Boundary::Unknown => lanes.metrics.fill(0),
                Boundary::Known(s) => {
                    lanes.metrics.fill(lanes.excluded);
                    lanes.metrics[s as usize] = 0;
                }
            }
            lanes.run(&symbols[..bits * self.n], self.n);
            let end_state = match end {
                Boundary::Known(s) => s as usize,
                Boundary::Unknown => best_state(&lanes.metrics),
            };
            (lanes.trace_back(bits, end_state, out), end_state)
        } else {
            match start {
                Boundary::Unknown => self.metrics.fill(0),
                Boundary::Known(s) => {
                    self.metrics.fill(EXCLUDED);
                    self.metrics[s as usize] = 0;
                }
            }
            for step in 0..bits {
                let group = &symbols[step * self.n..(step + 1) * self.n];
                self.step(group, step);
                if step % RENORMALIZE == RENORMALIZE - 1 {
                    let best = self.metrics.iter().copied().max().unwrap_or(0);
                    for m in &mut self.metrics {
                        *m = m.saturating_sub(best);
                    }
                }
            }
            let end_state = match end {
                Boundary::Known(s) => s as usize,
                Boundary::Unknown => best_state(&self.metrics),
            };
            let mut state = end_state;
            for step in (0..bits).rev() {
                if state & 1 == 1 {
                    out[step / 8] |= 0x80 >> (step % 8);
                }
                let word = self.decisions[step * self.words + state / 64];
                let from_high = (word >> (state % 64)) & 1 == 1;
                state = (state >> 1) | if from_high { half } else { 0 };
            }
            (state, end_state)
        };
        let start_state = u32::try_from(state).unwrap_or(0);
        let corrected = self.count_corrections(symbols, bits, start_state, out);
        Ok(ViterbiResult {
            bits,
            corrected_symbols: corrected,
            end_state: u32::try_from(end_state).unwrap_or(0),
        })
    }

    /// One add-compare-select step over every state, as butterflies: the predecessors `p`
    /// (oldest bit 0) and `p + half` (oldest bit 1) lead to the states `2p` and `2p + 1` (newest
    /// bit in bit 0).
    fn step(&mut self, group: &[i8], step: usize) {
        // Branch metric of each output index: correlation with the expected signs.
        let mut branch = [0i32; 16];
        for (index, metric) in branch.iter_mut().enumerate().take(1 << self.n) {
            for (p, &s) in group.iter().enumerate() {
                let s = i32::from(s);
                *metric += if (index >> (self.n - 1 - p)) & 1 == 1 {
                    -s
                } else {
                    s
                };
            }
        }
        let half = self.states >> 1;
        let decisions = &mut self.decisions[step * self.words..(step + 1) * self.words];
        let (low, high) = self.metrics.split_at(half);
        // Butterflies per 64-state decision word (32 butterflies), or all of them when fewer.
        let per_word = half.min(32);
        for (((word, low), high), (next, indices)) in decisions
            .iter_mut()
            .zip(low.chunks(per_word))
            .zip(high.chunks(per_word))
            .zip(
                self.next
                    .chunks_mut(2 * per_word)
                    .zip(self.butterflies.chunks(per_word)),
            )
        {
            let mut bits = 0u64;
            for (b, (((&ml, &mh), pair), index)) in low
                .iter()
                .zip(high)
                .zip(next.as_chunks_mut::<2>().0.iter_mut())
                .zip(indices)
                .enumerate()
            {
                let l0 = ml + branch[usize::from(index[0] & 15)];
                let h0 = mh + branch[usize::from(index[1] & 15)];
                let l1 = ml + branch[usize::from(index[2] & 15)];
                let h1 = mh + branch[usize::from(index[3] & 15)];
                let take0 = h0 > l0;
                let take1 = h1 > l1;
                pair[0] = if take0 { h0 } else { l0 };
                pair[1] = if take1 { h1 } else { l1 };
                bits |= (u64::from(take0) | (u64::from(take1) << 1)) << (2 * b);
            }
            *word = bits;
        }
        std::mem::swap(&mut self.metrics, &mut self.next);
    }

    /// Re-encodes the decoded bits from `start` and counts the hard decisions that differ.
    ///
    /// 64 steps at a time: the decoded bits of the steps are one word (least significant bit
    /// first, `previous` the 64 bits before them), the output of a polynomial is the exclusive or
    /// of that stream delayed by each register bit it taps, and the differences with the signs of
    /// its symbols are counted in one population count.
    fn count_corrections(&self, symbols: &[i8], bits: usize, start: u32, out: &[u8]) -> u32 {
        let n = self.n;
        // Bit `i` of the start state is the input bit `i + 1` steps before the first one.
        let mut previous = u64::from(start).reverse_bits();
        let mut errors = 0u32;
        for (chunk, group) in symbols[..bits * n].chunks(64 * n).enumerate() {
            let steps = group.len() / n;
            let mut octets = [0u8; 8];
            for (o, &decoded) in octets.iter_mut().zip(out.iter().skip(chunk * 8)) {
                *o = decoded;
            }
            // Packed most significant bit first: bit 63 of the big-endian word is the first step.
            let current = u64::from_be_bytes(octets).reverse_bits();
            let valid = if steps == 64 {
                u64::MAX
            } else {
                (1u64 << steps) - 1
            };
            for (p, &(taps, invert)) in self.taps.iter().enumerate() {
                let mut encoded = if invert { u64::MAX } else { 0 };
                let mut remaining = taps;
                while remaining != 0 {
                    let delay = remaining.trailing_zeros();
                    remaining &= remaining - 1;
                    encoded ^= if delay == 0 {
                        current
                    } else {
                        (current << delay) | (previous >> (64 - delay))
                    };
                }
                let mut hard = 0u64;
                for (i, step) in group.chunks_exact(n).enumerate() {
                    hard |= u64::from(step[p] < 0) << i;
                }
                errors += ((encoded ^ hard) & valid).count_ones();
            }
            previous = current;
        }
        errors
    }
}

#[cfg(test)]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::similar_names
)] // test generators: small values, paired names
mod tests {
    use super::*;

    fn code() -> ConvolutionalCode {
        ConvolutionalCode::new(7, &[0x79, 0x5B], &[false, false]).unwrap()
    }

    fn to_soft(coded: &[u8]) -> Vec<i8> {
        coded
            .iter()
            .map(|&b| if b == 1 { -64 } else { 64 })
            .collect()
    }

    fn pack(bits: &[u8]) -> Vec<u8> {
        let mut out = vec![0u8; bits.len().div_ceil(8)];
        for (i, &b) in bits.iter().enumerate() {
            out[i / 8] |= b << (7 - i % 8);
        }
        out
    }

    #[test]
    fn a_clean_block_decodes_exactly_with_no_correction() {
        let bits: Vec<u8> = (0..200u32)
            .map(|i| u8::from((i * 7 + i / 3) % 5 < 2))
            .collect();
        let coded = code().encode(&bits, 0);
        let mut decoder = ViterbiDecoder::new(&code(), 256).unwrap();
        let mut out = vec![0u8; 25];
        let r = decoder
            .decode(
                &to_soft(&coded),
                Boundary::Known(0),
                Boundary::Unknown,
                &mut out,
            )
            .unwrap();
        assert_eq!(r.bits, 200);
        assert_eq!(r.corrected_symbols, 0);
        assert_eq!(out, pack(&bits));
    }

    /// A deterministic generator (xorshift64*).
    fn generator(seed: u64) -> impl FnMut() -> u64 {
        let mut x = seed;
        move || {
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            x.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }
    }

    /// Both forms on the same block: the decoded bits, the corrections and the end state.
    fn compare(code: &ConvolutionalCode, symbols: &[i8], start: Boundary, end: Boundary) {
        let bits = symbols.len() / code.rate_inverse();
        let mut lanes = ViterbiDecoder::new(code, bits.max(1)).unwrap();
        let mut reference = ViterbiDecoder::reference(code, bits.max(1)).unwrap();
        assert!(lanes.uses_lanes());
        assert!(!reference.uses_lanes());
        let mut a = vec![0u8; bits.div_ceil(8)];
        let mut b = vec![0xFFu8; bits.div_ceil(8)];
        let ra = lanes.decode(symbols, start, end, &mut a).unwrap();
        let rb = reference.decode(symbols, start, end, &mut b).unwrap();
        assert_eq!(ra, rb);
        assert_eq!(a, b);
    }

    #[test]
    fn the_lane_form_decides_exactly_as_the_reference_form() {
        let mut next = generator(0x0123_4567_89AB_CDEF);
        let codes = [
            code(),
            ConvolutionalCode::new(7, &[0x79, 0x5B], &[false, true]).unwrap(),
            ConvolutionalCode::new(5, &[0x17, 0x19], &[false, false]).unwrap(),
            ConvolutionalCode::new(7, &[0x5B, 0x65, 0x7D], &[false, false, false]).unwrap(),
            ConvolutionalCode::new(9, &[0x1AF, 0x11D], &[false, false]).unwrap(),
            ConvolutionalCode::new(10, &[0x3F1, 0x2D7, 0x29B, 0x35D], &[false; 4]).unwrap(),
        ];
        for code in &codes {
            let n = code.rate_inverse();
            let states = 1u32 << (code.constraint() - 1);
            for round in 0..24 {
                let bits = [1usize, 7, 15, 16, 17, 64, 333, 1024, 2500][round % 9];
                let data: Vec<u8> = (0..bits).map(|_| (next() >> 63) as u8).collect();
                let coded = code.encode(&data, 0);
                // Noise from mild to hopeless, saturated symbols, erasures and `i8::MIN`.
                let sigma = [10.0, 30.0, 60.0, 200.0][round % 4];
                let symbols: Vec<i8> = coded
                    .iter()
                    .map(|&b| {
                        let g: f64 = (0..12)
                            .map(|_| (next() >> 11) as f64 / (1u64 << 53) as f64)
                            .sum::<f64>()
                            - 6.0;
                        let v = if b == 1 { -44.0 } else { 44.0 } + sigma * g;
                        match next() % 97 {
                            0 => 0,
                            1 => i8::MIN,
                            2 => i8::MAX,
                            #[allow(clippy::cast_possible_truncation)]
                            _ => v.round().clamp(-128.0, 127.0) as i8,
                        }
                    })
                    .collect();
                assert_eq!(symbols.len(), bits * n);
                let known = Boundary::Known((next() % u64::from(states)) as u32);
                for (start, end) in [
                    (Boundary::Known(0), Boundary::Unknown),
                    (Boundary::Unknown, Boundary::Unknown),
                    (known, known),
                    (Boundary::Unknown, Boundary::Known(0)),
                ] {
                    compare(code, &symbols, start, end);
                }
            }
        }
    }

    #[test]
    fn the_corrections_are_the_differences_with_the_re_encoded_path() {
        let mut next = generator(42);
        for code in [
            code(),
            ConvolutionalCode::new(7, &[0x79, 0x5B], &[false, true]).unwrap(),
            ConvolutionalCode::new(7, &[0x5B, 0x65, 0x7D], &[true, false, false]).unwrap(),
            ConvolutionalCode::new(3, &[0x7, 0x5], &[false, false]).unwrap(),
        ] {
            let n = code.rate_inverse();
            for bits in [1usize, 5, 63, 64, 65, 128, 200, 1000] {
                #[allow(clippy::cast_possible_truncation)]
                let symbols: Vec<i8> = (0..bits * n).map(|_| (next() >> 56) as u8 as i8).collect();
                let start = (next() % (1 << (code.constraint() - 1))) as u32;
                let mut decoder = ViterbiDecoder::new(&code, bits).unwrap();
                let mut out = vec![0u8; bits.div_ceil(8)];
                let result = decoder
                    .decode(
                        &symbols,
                        Boundary::Known(start),
                        Boundary::Unknown,
                        &mut out,
                    )
                    .unwrap();
                let decoded: Vec<u8> = (0..bits).map(|i| (out[i / 8] >> (7 - i % 8)) & 1).collect();
                let expected = code
                    .encode(&decoded, start)
                    .iter()
                    .zip(&symbols)
                    .filter(|&(&bit, &symbol)| u8::from(symbol < 0) != bit)
                    .count();
                assert_eq!(result.corrected_symbols as usize, expected, "{bits} bits");
                assert_eq!(result.end_state, code.state_after(&decoded, start));
            }
        }
    }

    #[test]
    fn the_lane_form_holds_the_worst_metrics() {
        // Every symbol at the extremes for the whole block: the metrics grow or fall as fast as
        // they can between two renormalizations.
        for code in [
            code(),
            ConvolutionalCode::new(10, &[0x3F1, 0x2D7, 0x29B, 0x35D], &[false; 4]).unwrap(),
        ] {
            let n = code.rate_inverse();
            for value in [i8::MIN, i8::MAX] {
                let symbols = vec![value; 4000 * n];
                compare(&code, &symbols, Boundary::Known(1), Boundary::Unknown);
            }
            let mut next = generator(7);
            let symbols: Vec<i8> = (0..4000 * n)
                .map(|_| if next() >> 63 == 1 { i8::MIN } else { i8::MAX })
                .collect();
            compare(&code, &symbols, Boundary::Known(0), Boundary::Unknown);
            compare(&code, &symbols, Boundary::Unknown, Boundary::Unknown);
        }
    }

    #[test]
    fn codes_without_the_symmetry_use_the_reference_form() {
        // The second polynomial does not tap the oldest bit; four states are too few for a group.
        let asymmetric = ConvolutionalCode::new(7, &[0x79, 0x5A], &[false, false]).unwrap();
        assert!(!ViterbiDecoder::new(&asymmetric, 64).unwrap().uses_lanes());
        let small = ConvolutionalCode::new(3, &[0x7, 0x5], &[false, false]).unwrap();
        assert!(!ViterbiDecoder::new(&small, 64).unwrap().uses_lanes());
        assert!(ViterbiDecoder::new(&code(), 64).unwrap().uses_lanes());
    }

    #[test]
    fn refusals() {
        let wide = ConvolutionalCode::new(11, &[0x400 | 1], &[false]).unwrap();
        assert!(ViterbiDecoder::new(&wide, 10).is_err());
        assert!(ViterbiDecoder::new(&code(), 0).is_err());
        let mut d = ViterbiDecoder::new(&code(), 4).unwrap();
        let mut out = [0u8; 4];
        assert!(
            d.decode(&[0; 10], Boundary::Unknown, Boundary::Unknown, &mut out)
                .is_err()
        );
        assert!(
            d.decode(&[0; 8], Boundary::Known(64), Boundary::Unknown, &mut out)
                .is_err()
        );
        assert!(
            d.decode(&[0; 8], Boundary::Unknown, Boundary::Unknown, &mut [])
                .is_err()
        );
    }
}
