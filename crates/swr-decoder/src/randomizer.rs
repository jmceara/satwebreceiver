// SPDX-License-Identifier: GPL-3.0-or-later

//! Pseudo-random sequence (de-)randomization (task 080). Generic: the generator polynomial, the
//! initial register and the span are arguments. Randomization and de-randomization are the same
//! XOR; the sequence restarts at every block.

use crate::error::DecoderError;

/// A pseudo-random sequence of `len` octets, generated once and applied by XOR.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PnSequence {
    octets: Vec<u8>,
}

impl PnSequence {
    /// The sequence of `h(x)` = `polynomial` (bit `e` = coefficient of `x^e`; degree `d` = the
    /// highest bit set, 2 to 32; the constant term must be set) from the register `initial`
    /// (`d` bits, the first `d` output bits, first output in bit `d − 1`), `len` octets long,
    /// most significant bit first. The recurrence is `a[i+d] = ⊕ a[i+e]` over every `e < d` whose
    /// coefficient is set.
    ///
    /// # Errors
    ///
    /// `InvalidParameter` for a degree outside 2–32, a polynomial without constant term, an
    /// all-zero initial register or `len` 0 or above 2²⁰.
    pub fn new(polynomial: u64, initial: u32, len: usize) -> Result<Self, DecoderError> {
        let degree = 63 - polynomial.leading_zeros().min(63);
        if polynomial == 0 || !(2..=32).contains(&degree) || polynomial & 1 == 0 {
            return Err(DecoderError::invalid("pn_sequence", "polynomial"));
        }
        let mask = if degree == 32 {
            u32::MAX
        } else {
            (1u32 << degree) - 1
        };
        if initial & mask == 0 {
            return Err(DecoderError::invalid("pn_sequence", "initial"));
        }
        if len == 0 || len > 1 << 20 {
            return Err(DecoderError::invalid("pn_sequence", "len"));
        }
        // Window of the last `degree` bits: a[i] in bit d−1 down to a[i+d−1] in bit 0.
        let taps = polynomial & u64::from(mask);
        let mut window = u64::from(initial & mask);
        let mut octets = vec![0u8; len];
        for octet in &mut octets {
            for _ in 0..8 {
                let first = (window >> (degree - 1)) & 1;
                // Bit d−1−e of the window holds a[i+e].
                let mut next = 0u64;
                for e in 0..degree {
                    if (taps >> e) & 1 == 1 {
                        next ^= (window >> (degree - 1 - e)) & 1;
                    }
                }
                window = ((window << 1) | next) & u64::from(mask);
                *octet = (*octet << 1) | u8::from(first == 1);
            }
        }
        Ok(Self { octets })
    }

    /// The sequence.
    #[must_use]
    pub fn octets(&self) -> &[u8] {
        &self.octets
    }

    /// XORs the sequence onto `data` from its first octet (as far as the shorter of the two).
    pub fn apply(&self, data: &mut [u8]) {
        for (d, p) in data.iter_mut().zip(&self.octets) {
            *d ^= p;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_maximal_sequence_of_degree_8_repeats_every_255_bits() {
        // x^8 + x^7 + x^5 + x^3 + 1 (a primitive polynomial), all-ones start.
        let pn = PnSequence::new(0x1A9, 0xFF, 255 * 2).unwrap();
        let bit = |i: usize| (pn.octets()[i / 8] >> (7 - i % 8)) & 1;
        for i in 0..255 * 8 {
            assert_eq!(bit(i), bit(i + 255));
        }
        let ones: usize = (0..255).map(|i| usize::from(bit(i))).sum();
        assert_eq!(ones, 128);
        let mut data = pn.octets().to_vec();
        pn.apply(&mut data);
        assert!(data.iter().all(|&d| d == 0));
    }

    #[test]
    fn refusals() {
        assert!(PnSequence::new(0, 1, 1).is_err());
        assert!(PnSequence::new(0x1A8, 0xFF, 1).is_err());
        assert!(PnSequence::new(0x1A9, 0, 1).is_err());
        assert!(PnSequence::new(0x1A9, 0xFF, 0).is_err());
        assert!(PnSequence::new(0b11, 1, 1).is_err());
    }
}
