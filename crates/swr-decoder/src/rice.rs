// SPDX-License-Identifier: GPL-3.0-or-later

//! Lossless Rice decoding of CCSDS 121.0 (Lossless Data Compression, Blue Book, issue 3), task 202.
//!
//! Written from the standard, not from an existing implementation
//! (`docs/architecture/decisions/ADR-020-rice-decoder-reimplementation.md`). Generic over its
//! parameters ([`RiceParameters`]): the protocol plugin passes the sample width, block size, line
//! length and options of its stream.
//!
//! Layout: a line of `samples_per_line` samples is one reference sample interval (RSI), padded to
//! whole blocks of `block_size` samples (the padding samples are decoded and dropped, as the
//! `szip` convention does). Each block starts with an option identifier: zero-block run or second
//! extension (identifier 0 followed by one bit), split-sample with `k = id − 1` (fundamental
//! sequences of the block first, then the `k` low bits of every sample), or no compression (all
//! ones). With preprocessing, the first block of every line carries the reference sample (raw,
//! `bits_per_sample` bits, right after the identifier and the extension bit) and the other samples
//! are prediction errors of the unit-delay predictor, mapped to non-negative integers; the inverse
//! mapping restores the samples. Lines follow each other with no alignment.
//!
//! Memory: the decoder holds one padded line (allocated by [`RiceDecoder::new`]); [`RiceDecoder::
//! decode`] appends at most `max_lines` lines to the caller's buffer. Hostile input never panics:
//! a fundamental sequence longer than any valid value, a zero-block run past the end of the line,
//! a value beyond the sample range or a line cut short are errors.

use crate::DecoderError;

/// Largest sample width supported, bits (samples are written in one or two octets).
pub const MAX_BITS_PER_SAMPLE: u8 = 16;
/// Block sizes of the standard.
pub const BLOCK_SIZES: [usize; 4] = [8, 16, 32, 64];
/// Blocks of a segment: a "remainder of segment" zero run ends at the next multiple of 64 blocks.
const SEGMENT_BLOCKS: usize = 64;
/// The zero-block count that means "remainder of segment".
const ROS: u32 = 5;
/// Largest fundamental-sequence value of the second-extension option (β = 12).
const SE_MAX: u32 = 90;
/// Longest line, samples (the 16-bit columns of an image structure).
pub const MAX_SAMPLES_PER_LINE: usize = 1 << 16;

/// Parameters of a Rice-coded stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RiceParameters {
    /// Sample width `n`, bits (1…16).
    pub bits_per_sample: u8,
    /// Samples per block `J` (8, 16, 32 or 64).
    pub block_size: usize,
    /// Samples of a line (1…65 536): one reference sample interval, padded to whole blocks.
    pub samples_per_line: usize,
    /// The unit-delay predictor and the mapping of its errors are applied.
    pub preprocess: bool,
    /// Samples wider than 8 bits are written most significant octet first (else least).
    pub msb_first: bool,
}

impl RiceParameters {
    /// Checks the ranges.
    ///
    /// # Errors
    ///
    /// [`DecoderError::InvalidParameter`] for the first parameter out of range.
    pub fn validate(&self) -> Result<(), DecoderError> {
        if self.bits_per_sample == 0 || self.bits_per_sample > MAX_BITS_PER_SAMPLE {
            return Err(DecoderError::invalid("rice", "bits_per_sample"));
        }
        if !BLOCK_SIZES.contains(&self.block_size) {
            return Err(DecoderError::invalid("rice", "block_size"));
        }
        if self.samples_per_line == 0 || self.samples_per_line > MAX_SAMPLES_PER_LINE {
            return Err(DecoderError::invalid("rice", "samples_per_line"));
        }
        Ok(())
    }

    /// Octets of one decoded sample (1 or 2).
    #[must_use]
    pub fn octets_per_sample(&self) -> usize {
        if self.bits_per_sample > 8 { 2 } else { 1 }
    }

    /// Octets of one decoded line.
    #[must_use]
    pub fn octets_per_line(&self) -> usize {
        self.samples_per_line * self.octets_per_sample()
    }

    /// Bits of the option identifier: 3 up to 8-bit samples, 4 up to 16.
    fn id_bits(&self) -> u32 {
        if self.bits_per_sample > 8 { 4 } else { 3 }
    }

    /// Blocks of a padded line.
    fn blocks_per_line(&self) -> usize {
        self.samples_per_line.div_ceil(self.block_size)
    }
}

/// Why a stream did not decode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RiceError {
    /// The input ended inside a line.
    Truncated,
    /// The input is not a valid stream for the parameters (the reason).
    Invalid(&'static str),
}

impl std::fmt::Display for RiceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Truncated => f.write_str("the coded data ended inside a line"),
            Self::Invalid(why) => write!(f, "invalid coded data: {why}"),
        }
    }
}

impl std::error::Error for RiceError {}

/// A most-significant-bit-first reader.
struct Bits<'a> {
    data: &'a [u8],
    position: usize,
}

impl Bits<'_> {
    fn remaining(&self) -> usize {
        (self.data.len() * 8).saturating_sub(self.position)
    }

    /// The next 57 bits or more, aligned to the most significant bit (zeros past the end).
    fn peek(&self) -> u64 {
        let at = self.position / 8;
        let mut word = [0u8; 8];
        let available = self.data.get(at..).unwrap_or(&[]);
        let n = available.len().min(8);
        word[..n].copy_from_slice(&available[..n]);
        u64::from_be_bytes(word) << (self.position % 8)
    }

    /// `n` bits (0…32).
    #[allow(clippy::cast_possible_truncation)] // at most 32 bits are kept
    fn read(&mut self, n: u32) -> Result<u32, RiceError> {
        if n == 0 {
            return Ok(0);
        }
        if self.remaining() < n as usize {
            return Err(RiceError::Truncated);
        }
        let value = self.peek() >> (64 - n);
        self.position += n as usize;
        Ok(value as u32)
    }

    /// A fundamental sequence: the number of zeros before the next one, at most `limit`.
    #[allow(clippy::cast_possible_truncation)] // at most 64 zeros per step
    fn fundamental(&mut self, limit: u32) -> Result<u32, RiceError> {
        let mut count = 0u32;
        loop {
            let remaining = self.remaining();
            if remaining == 0 {
                return Err(RiceError::Truncated);
            }
            let valid = remaining.min(56);
            let zeros = self.peek().leading_zeros() as usize;
            if zeros < valid {
                count = count.saturating_add(zeros as u32);
                self.position += zeros + 1;
                return if count > limit {
                    Err(RiceError::Invalid("fundamental sequence out of range"))
                } else {
                    Ok(count)
                };
            }
            count = count.saturating_add(valid as u32);
            self.position += valid;
            if count > limit {
                return Err(RiceError::Invalid("fundamental sequence out of range"));
            }
        }
    }
}

/// A decoder for one set of parameters; reuse it for every packet of a stream.
#[derive(Debug)]
pub struct RiceDecoder {
    parameters: RiceParameters,
    /// One padded line of mapped values (or samples without preprocessing).
    line: Vec<u32>,
    /// Largest sample value, `2ⁿ − 1`.
    max: u32,
}

impl RiceDecoder {
    /// A decoder; allocates one padded line.
    ///
    /// # Errors
    ///
    /// [`DecoderError::InvalidParameter`] when a parameter is out of range.
    pub fn new(parameters: RiceParameters) -> Result<Self, DecoderError> {
        parameters.validate()?;
        Ok(Self {
            line: vec![0; parameters.blocks_per_line() * parameters.block_size],
            max: (1u32 << parameters.bits_per_sample) - 1,
            parameters,
        })
    }

    /// The parameters.
    #[must_use]
    pub fn parameters(&self) -> &RiceParameters {
        &self.parameters
    }

    /// Decodes up to `max_lines` lines of `input` and appends their samples to `out`
    /// ([`RiceParameters::octets_per_line`] octets each). Decoding stops after `max_lines` lines, at
    /// the end of the input, or when a line after the first starts in the last 7 bits and does not
    /// complete there (the padding of the last octet); anything after is ignored. Returns the lines appended; on error, the complete lines before
    /// it stay appended.
    ///
    /// # Errors
    ///
    /// [`RiceError::Truncated`] when the input ends inside a line, [`RiceError::Invalid`] when it
    /// is not a valid stream.
    pub fn decode(
        &mut self,
        input: &[u8],
        max_lines: usize,
        out: &mut Vec<u8>,
    ) -> Result<usize, RiceError> {
        let mut bits = Bits {
            data: input,
            position: 0,
        };
        let mut lines = 0;
        while lines < max_lines && bits.remaining() > 0 {
            let left = bits.remaining();
            match self.decode_line(&mut bits) {
                Ok(()) => {}
                // The padding of the last octet after at least one line.
                Err(RiceError::Truncated) if lines > 0 && left < 8 => break,
                Err(e) => return Err(e),
            }
            self.write_line(out);
            lines += 1;
        }
        Ok(lines)
    }

    // The standard's notation: n bits per sample, J samples per block, k split bits.
    #[allow(clippy::many_single_char_names, clippy::cast_possible_truncation)]
    fn decode_line(&mut self, bits: &mut Bits<'_>) -> Result<(), RiceError> {
        let p = self.parameters;
        let j = p.block_size;
        let n = u32::from(p.bits_per_sample);
        let id_bits = p.id_bits();
        let uncompressed = (1u32 << id_bits) - 1;
        let blocks = p.blocks_per_line();
        let max = self.max;
        let line = &mut self.line;
        let mut at = 0usize;
        while at < line.len() {
            let reference = usize::from(p.preprocess && at == 0);
            let id = bits.read(id_bits)?;
            if id == 0 {
                let second_extension = bits.read(1)? == 1;
                if reference == 1 {
                    line[0] = bits.read(n)?;
                }
                if second_extension {
                    let mut i = reference;
                    while i < j {
                        let m = bits.fundamental(SE_MAX)?;
                        let (beta, first) = second_extension_pair(m);
                        let second = m - first;
                        if i % 2 == 0 {
                            line[at + i] = check(beta - second, max)?;
                            i += 1;
                        }
                        line[at + i] = check(second, max)?;
                        i += 1;
                    }
                    at += j;
                } else {
                    let f = bits.fundamental(SEGMENT_BLOCKS as u32)? + 1;
                    let run = match f {
                        ROS => {
                            let done = at / j;
                            (blocks - done).min(SEGMENT_BLOCKS - done % SEGMENT_BLOCKS)
                        }
                        f if f > ROS => (f - 1) as usize,
                        f => f as usize,
                    };
                    let end = at + run * j;
                    if end > line.len() {
                        return Err(RiceError::Invalid(
                            "zero-block run past the end of the line",
                        ));
                    }
                    line[at + reference..end].fill(0);
                    at = end;
                }
            } else if id == uncompressed {
                for value in &mut line[at..at + j] {
                    *value = bits.read(n)?;
                }
                at += j;
            } else {
                let k = id - 1;
                if reference == 1 {
                    line[at] = bits.read(n)?;
                }
                let limit = max >> k;
                for value in &mut line[at + reference..at + j] {
                    *value = bits.fundamental(limit)? << k;
                }
                if k > 0 {
                    for value in &mut line[at + reference..at + j] {
                        *value = check(*value | bits.read(k)?, max)?;
                    }
                }
                at += j;
            }
        }
        Ok(())
    }

    /// Restores the samples of the decoded line (without its padding) and appends them.
    fn write_line(&self, out: &mut Vec<u8>) {
        let p = &self.parameters;
        let max = self.max;
        let mut previous = 0u32;
        for (i, &value) in self.line[..p.samples_per_line].iter().enumerate() {
            let sample = if !p.preprocess || i == 0 {
                value
            } else {
                unmap(value, previous, max)
            };
            previous = sample;
            if p.bits_per_sample > 8 {
                let [_, _, hi, lo] = sample.to_be_bytes();
                if p.msb_first {
                    out.extend_from_slice(&[hi, lo]);
                } else {
                    out.extend_from_slice(&[lo, hi]);
                }
            } else {
                #[allow(clippy::cast_possible_truncation)] // at most 8 bits
                out.push(sample as u8);
            }
        }
    }
}

fn check(value: u32, max: u32) -> Result<u32, RiceError> {
    if value > max {
        Err(RiceError::Invalid("value beyond the sample range"))
    } else {
        Ok(value)
    }
}

/// The pair sum `β` and the first codeword of its group, `β(β+1)/2`, of a second-extension value.
fn second_extension_pair(m: u32) -> (u32, u32) {
    let mut beta = 0;
    while (beta + 1) * (beta + 2) / 2 <= m {
        beta += 1;
    }
    (beta, beta * (beta + 1) / 2)
}

/// The inverse of the preprocessor's mapping: the sample from its mapped prediction error `delta`
/// and the prediction (the previous sample). `delta` is at most `max`, so the sample is in range.
fn unmap(delta: u32, predicted: u32, max: u32) -> u32 {
    let theta = predicted.min(max - predicted);
    if delta <= 2 * theta {
        if delta.is_multiple_of(2) {
            predicted + delta / 2
        } else {
            predicted - delta.div_ceil(2)
        }
    } else if theta == predicted {
        // Closer to the minimum: only a positive error reaches beyond θ.
        delta
    } else {
        max - delta
    }
}

/// A test-only encoder (feature `test-support`): the inverse of [`RiceDecoder`], for round trips
/// and for synthetic compressed files. Never built into the application.
#[cfg(any(test, feature = "test-support"))]
#[allow(
    clippy::many_single_char_names,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
pub mod testing {
    use super::{RiceParameters, SEGMENT_BLOCKS};

    /// How the encoder chooses the option of each block.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Choice {
        /// The shortest option (zero-block runs included).
        Best,
        /// Split-sample with this `k` where it fits (else no compression); zero blocks still run.
        Split(u32),
        /// Second extension everywhere it fits (else the shortest); no zero-block runs.
        SecondExtension,
        /// No compression everywhere.
        Uncompressed,
    }

    struct Writer {
        out: Vec<u8>,
        bits: u64,
        used: u32,
    }

    impl Writer {
        fn put(&mut self, value: u64, n: u32) {
            for i in (0..n).rev() {
                self.bits = (self.bits << 1) | ((value >> i) & 1);
                self.used += 1;
                if self.used == 8 {
                    self.out.push(self.bits as u8);
                    self.bits = 0;
                    self.used = 0;
                }
            }
        }

        fn fundamental(&mut self, m: u64) {
            for _ in 0..m {
                self.put(0, 1);
            }
            self.put(1, 1);
        }

        fn finish(mut self) -> Vec<u8> {
            if self.used > 0 {
                self.put(0, 8 - self.used);
            }
            self.out
        }
    }

    fn map(sample: u32, predicted: u32, max: u32) -> u32 {
        let delta = i64::from(sample) - i64::from(predicted);
        let theta = i64::from(predicted.min(max - predicted));
        let mapped = if (0..=theta).contains(&delta) {
            2 * delta
        } else if (-theta..0).contains(&delta) {
            2 * delta.abs() - 1
        } else {
            theta + delta.abs()
        };
        mapped as u32
    }

    /// Encodes `lines` (each `samples_per_line` samples, below `2ⁿ`) as one stream.
    ///
    /// # Panics
    ///
    /// When the parameters are invalid or a line has the wrong length (test code).
    #[must_use]
    #[allow(clippy::panic, clippy::too_many_lines)]
    pub fn encode(parameters: &RiceParameters, lines: &[Vec<u32>], choice: Choice) -> Vec<u8> {
        parameters.validate().unwrap_or_else(|e| panic!("{e}"));
        let n = u32::from(parameters.bits_per_sample);
        let max = (1u32 << n) - 1;
        let j = parameters.block_size;
        let id_bits = parameters.id_bits();
        let max_k = (1u32 << id_bits) - 3;
        let blocks = parameters.blocks_per_line();
        let mut w = Writer {
            out: Vec::new(),
            bits: 0,
            used: 0,
        };
        for line in lines {
            assert_eq!(line.len(), parameters.samples_per_line);
            let mut padded = line.clone();
            padded.resize(blocks * j, *line.last().unwrap_or(&0));
            let mut values = padded.clone();
            if parameters.preprocess {
                for i in 1..values.len() {
                    values[i] = map(padded[i], padded[i - 1], max);
                }
            }
            let mut b = 0;
            while b < blocks {
                let reference = usize::from(parameters.preprocess && b == 0);
                let block = &values[b * j..(b + 1) * j];
                let data = &block[reference..];
                let zero = data.iter().all(|&v| v == 0);
                if zero && choice != Choice::SecondExtension && choice != Choice::Uncompressed {
                    // A run of zero blocks inside the segment.
                    let mut run = 1;
                    while b + run < blocks
                        && (b + run) % SEGMENT_BLOCKS != 0
                        && values[(b + run) * j..(b + run + 1) * j]
                            .iter()
                            .all(|&v| v == 0)
                    {
                        run += 1;
                    }
                    let to_end = b + run == blocks || (b + run) % SEGMENT_BLOCKS == 0;
                    w.put(0, id_bits);
                    w.put(0, 1);
                    if reference == 1 {
                        w.put(u64::from(block[0]), n);
                    }
                    if to_end && run >= 5 {
                        w.fundamental(4);
                    } else if run <= 4 {
                        w.fundamental(run as u64 - 1);
                    } else {
                        w.fundamental(run as u64);
                    }
                    b += run;
                    continue;
                }
                // Costs of each option, bits after the identifier and the reference.
                let split_cost = |k: u32| -> u64 {
                    data.iter()
                        .map(|&v| u64::from(v >> k) + 1 + u64::from(k))
                        .sum()
                };
                let se_cost = || -> Option<u64> {
                    let mut cost = 1u64;
                    let mut i = reference;
                    while i < j {
                        let (a, c) = if i % 2 == 0 {
                            (block[i], block[i + 1])
                        } else {
                            (0, block[i])
                        };
                        let s = u64::from(a) + u64::from(c);
                        let m = s * (s + 1) / 2 + u64::from(c);
                        if m > 90 {
                            return None;
                        }
                        cost += m + 1;
                        i += if i % 2 == 0 { 2 } else { 1 };
                    }
                    Some(cost)
                };
                let raw_cost = (data.len() as u64) * u64::from(n);
                let option = match choice {
                    Choice::Uncompressed => None,
                    Choice::Split(k) => (k <= max_k && split_cost(k) < 1 << 40).then_some(Some(k)),
                    Choice::SecondExtension => se_cost().map(|_| None),
                    Choice::Best => {
                        let mut best: (u64, Option<Option<u32>>) = (raw_cost, None);
                        for k in 0..=max_k.min(n.saturating_sub(1)) {
                            let c = split_cost(k);
                            if c < best.0 {
                                best = (c, Some(Some(k)));
                            }
                        }
                        if let Some(c) = se_cost()
                            && c < best.0
                        {
                            best = (c, Some(None));
                        }
                        best.1
                    }
                };
                let option = match (choice, option) {
                    (Choice::SecondExtension, None) => {
                        // No second extension for this block: the best split, else raw.
                        (0..=max_k)
                            .map(|k| (split_cost(k), k))
                            .filter(|&(c, _)| c < raw_cost)
                            .min()
                            .map(|(_, k)| Some(k))
                    }
                    (Choice::SecondExtension, Some(_)) => Some(None),
                    (_, o) => o,
                };
                match option {
                    Some(Some(k)) => {
                        w.put(u64::from(k + 1), id_bits);
                        if reference == 1 {
                            w.put(u64::from(block[0]), n);
                        }
                        for &v in data {
                            w.fundamental(u64::from(v >> k));
                        }
                        if k > 0 {
                            for &v in data {
                                w.put(u64::from(v & ((1 << k) - 1)), k);
                            }
                        }
                    }
                    Some(None) => {
                        w.put(0, id_bits);
                        w.put(1, 1);
                        if reference == 1 {
                            w.put(u64::from(block[0]), n);
                        }
                        let mut i = reference;
                        while i < j {
                            let (a, c) = if i % 2 == 0 {
                                (block[i], block[i + 1])
                            } else {
                                (0, block[i])
                            };
                            let s = u64::from(a) + u64::from(c);
                            w.fundamental(s * (s + 1) / 2 + u64::from(c));
                            i += if i % 2 == 0 { 2 } else { 1 };
                        }
                    }
                    None => {
                        w.put((1 << id_bits) - 1, id_bits);
                        for &v in block {
                            w.put(u64::from(v), n);
                        }
                    }
                }
                b += 1;
            }
        }
        w.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mapping_inverts_for_every_pair_of_8_bit_samples() {
        for predicted in 0..=255u32 {
            for sample in 0..=255u32 {
                let delta = i64::from(sample) - i64::from(predicted);
                let theta = i64::from(predicted.min(255 - predicted));
                let mapped = if (0..=theta).contains(&delta) {
                    2 * delta
                } else if (-theta..0).contains(&delta) {
                    2 * delta.abs() - 1
                } else {
                    theta + delta.abs()
                };
                assert!(mapped <= 255);
                assert_eq!(
                    unmap(u32::try_from(mapped).unwrap(), predicted, 255),
                    sample
                );
            }
        }
    }

    #[test]
    fn second_extension_pairs_follow_the_triangle() {
        assert_eq!(second_extension_pair(0), (0, 0));
        assert_eq!(second_extension_pair(1), (1, 1));
        assert_eq!(second_extension_pair(2), (1, 1));
        assert_eq!(second_extension_pair(3), (2, 3));
        assert_eq!(second_extension_pair(90), (12, 78));
    }
}
