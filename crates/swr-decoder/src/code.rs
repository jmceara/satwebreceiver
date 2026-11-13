// SPDX-License-Identifier: GPL-3.0-or-later

//! Encoders used to know what a sync marker looks like on the channel: differential (NRZ-M)
//! encoding and convolutional encoding. Generic: polynomials, constraint length and conventions are
//! arguments. Decoding (Viterbi, NRZ-M decoding) belongs to error correction (task 080).

use crate::error::DecoderError;

/// NRZ-M (differential, "mark") encoding: `e[i] = e[i−1] ⊕ b[i]`, from the state `initial`
/// (the encoded bit before the first one). Bits are 0 or 1, one per element.
#[must_use]
pub fn nrzm_encode(bits: &[u8], initial: u8) -> Vec<u8> {
    let mut state = initial & 1;
    bits.iter()
        .map(|&b| {
            state ^= b & 1;
            state
        })
        .collect()
}

/// A convolutional code of rate `1/n` (`n` = number of polynomials, 1 to 4) and constraint length
/// `K` (2 to 16). Polynomial bit `K−1` (the most significant used bit) taps the newest input bit,
/// bit 0 the oldest; outputs are written in the order of the polynomials, each inverted when its
/// `invert` flag is set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConvolutionalCode {
    constraint: u32,
    polynomials: Vec<u32>,
    invert: Vec<bool>,
}

impl ConvolutionalCode {
    /// A code of constraint length `constraint` with `polynomials` (each non-zero and below
    /// `2^K`) and one inversion flag per polynomial.
    ///
    /// # Errors
    ///
    /// `InvalidParameter` for a constraint length outside 2–16, 1 to 4 polynomials not given, a
    /// polynomial of 0 or `2^K` or more, or a flag count that differs.
    pub fn new(
        constraint: u32,
        polynomials: &[u32],
        invert: &[bool],
    ) -> Result<Self, DecoderError> {
        if !(2..=16).contains(&constraint) {
            return Err(DecoderError::invalid("convolutional_code", "constraint"));
        }
        if polynomials.is_empty()
            || polynomials.len() > 4
            || polynomials
                .iter()
                .any(|&p| p == 0 || p >= (1 << constraint))
        {
            return Err(DecoderError::invalid("convolutional_code", "polynomials"));
        }
        if invert.len() != polynomials.len() {
            return Err(DecoderError::invalid("convolutional_code", "invert"));
        }
        Ok(Self {
            constraint,
            polynomials: polynomials.to_vec(),
            invert: invert.to_vec(),
        })
    }

    /// Encodes `bits` (0 or 1 each) from the register holding `state` (the previous `K−1` input
    /// bits, newest in bit 0); returns `n` output bits per input bit.
    #[must_use]
    pub fn encode(&self, bits: &[u8], state: u32) -> Vec<u8> {
        let k = self.constraint;
        let mask = (1u32 << k) - 1;
        let mut register = state & (mask >> 1);
        let mut out = Vec::with_capacity(bits.len() * self.polynomials.len());
        for &bit in bits {
            // Register bit 0 = newest; polynomial bit K−1 taps the newest: reverse the register.
            register = ((register << 1) | u32::from(bit & 1)) & mask;
            let reversed = register.reverse_bits() >> (32 - k);
            for (polynomial, &invert) in self.polynomials.iter().zip(&self.invert) {
                let parity = u8::try_from((reversed & polynomial).count_ones() & 1).unwrap_or(0);
                out.push(parity ^ u8::from(invert));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nrzm_is_a_running_parity() {
        assert_eq!(nrzm_encode(&[1, 0, 1, 1, 0], 0), [1, 1, 0, 1, 1]);
        assert_eq!(nrzm_encode(&[1, 0, 1, 1, 0], 1), [0, 0, 1, 0, 0]);
        assert_eq!(nrzm_encode(&[], 1), Vec::<u8>::new());
    }

    #[test]
    fn the_impulse_response_is_the_polynomials() {
        // A single 1 into an empty register gives, per step, the polynomial bits from the most
        // significant (newest tap) down.
        let code = ConvolutionalCode::new(7, &[0b111_1001, 0b101_1011], &[false, false]).unwrap();
        let out = code.encode(&[1, 0, 0, 0, 0, 0, 0], 0);
        let g1: Vec<u8> = out.iter().step_by(2).copied().collect();
        let g2: Vec<u8> = out.iter().skip(1).step_by(2).copied().collect();
        assert_eq!(g1, [1, 1, 1, 1, 0, 0, 1]);
        assert_eq!(g2, [1, 0, 1, 1, 0, 1, 1]);
        let inverted =
            ConvolutionalCode::new(7, &[0b111_1001, 0b101_1011], &[false, true]).unwrap();
        let out = inverted.encode(&[0, 0], 0);
        assert_eq!(out, [0, 1, 0, 1]);
    }

    #[test]
    fn the_register_state_continues_a_stream() {
        let code = ConvolutionalCode::new(7, &[0x79, 0x5B], &[false, false]).unwrap();
        let bits = [1, 0, 1, 1, 0, 0, 1, 0, 1, 1];
        let whole = code.encode(&bits, 0);
        let state = bits[..4].iter().fold(0u32, |s, &b| (s << 1) | u32::from(b));
        let mut split = code.encode(&bits[..4], 0);
        split.extend(code.encode(&bits[4..], state));
        assert_eq!(whole, split);
    }

    #[test]
    fn refusals() {
        assert!(ConvolutionalCode::new(1, &[1], &[false]).is_err());
        assert!(ConvolutionalCode::new(7, &[], &[]).is_err());
        assert!(ConvolutionalCode::new(7, &[0x80], &[false]).is_err());
        assert!(ConvolutionalCode::new(7, &[0x79], &[false, true]).is_err());
    }
}
