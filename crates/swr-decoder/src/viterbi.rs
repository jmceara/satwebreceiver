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
    /// Output index (bit `n−1−p` = output of polynomial `p`) of each `K`-bit register value.
    outputs: Vec<u8>,
    /// Per butterfly `p`: output indices of the registers into `2p` from `p` and from `p + half`,
    /// then into `2p + 1` from both.
    butterflies: Vec<[u8; 4]>,
    metrics: Vec<i32>,
    next: Vec<i32>,
    decisions: Vec<u64>,
    words: usize,
    max_bits: usize,
}

/// Steps between two renormalizations of the path metrics (the largest growth per step is
/// `n × 127`; `i32` holds far more than this many steps).
const RENORMALIZE: usize = 1024;
/// Metric of the states excluded by a known start.
const EXCLUDED: i32 = -(1 << 24);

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
        Ok(Self {
            code: code.clone(),
            n,
            states,
            outputs,
            butterflies,
            metrics: vec![0; states],
            next: vec![0; states],
            decisions: vec![0; words * max_bits],
            words,
            max_bits,
        })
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
            Boundary::Unknown => self
                .metrics
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(&a.0)))
                .map_or(0, |(i, _)| i),
        };
        out[..bits.div_ceil(8)].fill(0);
        let half = self.states >> 1;
        let mut state = end_state;
        for step in (0..bits).rev() {
            if state & 1 == 1 {
                out[step / 8] |= 0x80 >> (step % 8);
            }
            let word = self.decisions[step * self.words + state / 64];
            let from_high = (word >> (state % 64)) & 1 == 1;
            state = (state >> 1) | if from_high { half } else { 0 };
        }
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
    fn count_corrections(&self, symbols: &[i8], bits: usize, start: u32, out: &[u8]) -> u32 {
        let register_mask = (1usize << self.code.constraint()) - 1;
        let mut register = start as usize;
        let mut errors = 0u32;
        for step in 0..bits {
            let bit = usize::from((out[step / 8] >> (7 - step % 8)) & 1);
            register = ((register << 1) | bit) & register_mask;
            let index = self.outputs[register];
            for (p, &s) in symbols[step * self.n..(step + 1) * self.n]
                .iter()
                .enumerate()
            {
                let expected = (index >> (self.n - 1 - p)) & 1;
                errors += u32::from(u8::from(s < 0) != expected);
            }
        }
        errors
    }
}

#[cfg(test)]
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
