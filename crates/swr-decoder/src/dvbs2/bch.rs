// SPDX-License-Identifier: GPL-3.0-or-later

//! The BCH code (EN 302 307-1 clause 5.3.1): 38 880 bits, 192 of them parity, 12 errors corrected,
//! over GF(2^16) with the primitive polynomial `g1` of table 6a.
//!
//! The first bit sent is the coefficient of the highest power. The remainder of the codeword by
//! the generator is zero for a frame without errors, which ends the work; otherwise the syndromes
//! are taken from the remainder, the error locator from the Berlekamp-Massey algorithm and the
//! positions by trying every bit of the frame. A locator without as many roots in the frame as its
//! degree means more than 12 errors: the frame is left as received.

use super::LDPC_DATA_BITS;

/// `g1` to `g12` of table 6a; bit `i` is the coefficient of `x^i`.
pub(super) const FACTORS: [u32; 12] = [
    0b1_0000_0000_0010_1101,
    0b1_0000_0001_0111_0011,
    0b1_0000_1111_1011_1101,
    0b1_0101_1010_0101_0101,
    0b1_0001_1111_0010_1111,
    0b1_1111_0111_1011_0101,
    0b1_1010_1111_0110_0101,
    0b1_0111_0011_0110_0111,
    0b1_0000_1110_1010_0001,
    0b1_0111_0101_1010_0111,
    0b1_0011_1010_0010_1101,
    0b1_0001_1010_1110_0011,
];
const CORRECTS: usize = 12;
/// Bits of parity.
const PARITY_BITS: usize = 192;
/// Order of the multiplicative group.
const ORDER: usize = 65_535;

/// A polynomial of degree below 192, most significant word first.
type Remainder = [u64; 3];

#[derive(Clone, Debug)]
pub(super) struct Bch {
    /// Change of the remainder for each octet that leaves it.
    table: Vec<Remainder>,
    /// Powers of the primitive element, twice over.
    power: Vec<u16>,
    log: Vec<u16>,
}

fn xor(a: Remainder, b: Remainder) -> Remainder {
    [a[0] ^ b[0], a[1] ^ b[1], a[2] ^ b[2]]
}

/// The generator without its highest power, `x^192`.
fn generator() -> Remainder {
    // Bit i is the coefficient of x^i.
    let mut product = [0_u64; 4];
    product[0] = 1;
    for factor in FACTORS {
        let mut next = [0_u64; 4];
        for shift in (0..=16).filter(|s| factor >> s & 1 == 1) {
            let mut carry = 0;
            for (n, p) in next.iter_mut().zip(&product) {
                *n ^= p << shift | carry;
                carry = if shift == 0 { 0 } else { p >> (64 - shift) };
            }
        }
        product = next;
    }
    [product[2], product[1], product[0]]
}

impl Bch {
    pub(super) fn new() -> Self {
        let generator = generator();
        let table = (0..256_u64)
            .map(|octet| {
                let mut r = [octet << 56, 0, 0];
                for _ in 0..8 {
                    let out = r[0] >> 63;
                    r = [r[0] << 1 | r[1] >> 63, r[1] << 1 | r[2] >> 63, r[2] << 1];
                    if out == 1 {
                        r = xor(r, generator);
                    }
                }
                r
            })
            .collect();
        let mut power = vec![0; 2 * ORDER];
        let mut log = vec![0; ORDER + 1];
        let mut value = 1_u32;
        for i in 0..ORDER {
            #[allow(clippy::cast_possible_truncation)] // Below 2^16 after the reduction.
            let element = value as u16;
            (power[i], power[i + ORDER]) = (element, element);
            log[usize::from(element)] = u16::try_from(i).unwrap_or(0);
            value <<= 1;
            if value > 0xFFFF {
                value ^= FACTORS[0];
            }
        }
        Self { table, power, log }
    }

    fn multiply(&self, a: u16, b: u16) -> u16 {
        if a == 0 || b == 0 {
            return 0;
        }
        self.power[usize::from(self.log[usize::from(a)]) + usize::from(self.log[usize::from(b)])]
    }

    fn divide(&self, a: u16, b: u16) -> u16 {
        if a == 0 {
            return 0;
        }
        self.power
            [usize::from(self.log[usize::from(a)]) + ORDER - usize::from(self.log[usize::from(b)])]
    }

    /// The remainder of the polynomial times `x^192` by the generator: the parity of `data`.
    pub(super) fn parity(&self, data: &[u8]) -> Remainder {
        data.iter().fold([0; 3], |r, &octet| {
            let out = r[0].to_be_bytes()[0] ^ octet;
            let shifted = [r[0] << 8 | r[1] >> 56, r[1] << 8 | r[2] >> 56, r[2] << 8];
            xor(shifted, self.table[usize::from(out)])
        })
    }

    /// Corrects a codeword in place; the number of bits corrected, or `None` when there are more
    /// errors than the code corrects (nothing is changed then).
    pub(super) fn correct(&self, codeword: &mut [u8]) -> Option<u32> {
        let (data, received) = codeword.split_at(codeword.len() - PARITY_BITS / 8);
        let mut difference = self.parity(data);
        for (word, octets) in difference.iter_mut().zip(received.as_chunks::<8>().0) {
            *word ^= u64::from_be_bytes(*octets);
        }
        if difference == [0; 3] {
            return Some(0);
        }
        let locator = self.locator(&self.syndromes(&difference))?;
        let positions = self.roots(&locator)?;
        for &position in &positions[..locator.degree] {
            let from_start = LDPC_DATA_BITS - 1 - position;
            codeword[from_start / 8] ^= 0x80 >> (from_start % 8);
        }
        u32::try_from(locator.degree).ok()
    }

    /// The remainder at the first 24 powers of the primitive element.
    fn syndromes(&self, remainder: &Remainder) -> [u16; 2 * CORRECTS] {
        let mut syndromes = [0; 2 * CORRECTS];
        for degree in 0..PARITY_BITS {
            if remainder[2 - degree / 64] >> (degree % 64) & 1 == 1 {
                for (i, syndrome) in syndromes.iter_mut().enumerate() {
                    *syndrome ^= self.power[(i + 1) * degree % ORDER];
                }
            }
        }
        syndromes
    }

    /// Berlekamp-Massey; `None` when the locator is longer than the code corrects.
    fn locator(&self, syndromes: &[u16; 2 * CORRECTS]) -> Option<Locator> {
        const SIZE: usize = 2 * CORRECTS + 1;
        let mut current = [0_u16; SIZE];
        let mut previous = [0_u16; SIZE];
        (current[0], previous[0]) = (1, 1);
        let (mut length, mut gap, mut scale) = (0, 1, 1_u16);
        for n in 0..syndromes.len() {
            let discrepancy = (1..=length).fold(syndromes[n], |sum, i| {
                sum ^ self.multiply(current[i], syndromes[n - i])
            });
            if discrepancy == 0 {
                gap += 1;
                continue;
            }
            let factor = self.divide(discrepancy, scale);
            let before = current;
            for i in gap..SIZE {
                current[i] ^= self.multiply(factor, previous[i - gap]);
            }
            if 2 * length <= n {
                length = n + 1 - length;
                (previous, scale, gap) = (before, discrepancy, 1);
            } else {
                gap += 1;
            }
        }
        let degree = current.iter().rposition(|&c| c != 0)?;
        if degree != length || degree > CORRECTS {
            return None;
        }
        let mut coefficients = [0; CORRECTS + 1];
        coefficients.copy_from_slice(&current[..=CORRECTS]);
        Some(Locator {
            coefficients,
            degree,
        })
    }

    /// The error positions, as powers of `x`; `None` unless there is one per degree in the frame.
    fn roots(&self, locator: &Locator) -> Option<[usize; CORRECTS]> {
        let mut positions = [0; CORRECTS];
        let mut found = 0;
        // Logarithms of the terms at the inverse of the element of each position; the term of
        // degree i loses i at every step.
        let mut terms = [None; CORRECTS + 1];
        for (term, &c) in terms.iter_mut().zip(&locator.coefficients) {
            *term = (c != 0).then(|| usize::from(self.log[usize::from(c)]));
        }
        for position in 0..LDPC_DATA_BITS {
            let mut sum = 0;
            for (i, term) in terms.iter_mut().enumerate() {
                if let Some(log) = term {
                    sum ^= self.power[*log];
                    *log = if *log >= i {
                        *log - i
                    } else {
                        *log + ORDER - i
                    };
                }
            }
            if sum == 0 {
                if found == locator.degree {
                    return None;
                }
                positions[found] = position;
                found += 1;
            }
        }
        (found == locator.degree).then_some(positions)
    }
}

struct Locator {
    coefficients: [u16; CORRECTS + 1],
    degree: usize,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn codeword(bch: &Bch) -> Vec<u8> {
        let mut data: Vec<u8> = (0..38_688 / 8)
            .map(|i| u8::try_from(i * 37 % 253).unwrap())
            .collect();
        for word in bch.parity(&data) {
            data.extend_from_slice(&word.to_be_bytes());
        }
        data
    }

    /// Distinct positions from a fixed generator.
    fn positions(state: &mut u64, count: usize) -> Vec<usize> {
        let mut found = Vec::new();
        while found.len() < count {
            *state = state.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(11);
            let p = usize::try_from(*state >> 33).unwrap() % LDPC_DATA_BITS;
            if !found.contains(&p) {
                found.push(p);
            }
        }
        found
    }

    #[test]
    fn each_factor_has_the_odd_power_it_stands_for_as_a_root() {
        let bch = Bch::new();
        for (i, factor) in FACTORS.iter().enumerate() {
            let sum = (0..=16)
                .filter(|d| factor >> d & 1 == 1)
                .fold(0, |sum, d| sum ^ bch.power[(2 * i + 1) * d]);
            assert_eq!(sum, 0, "g{}", i + 1);
        }
        // The primitive element has the full order: every logarithm but that of 1 is not zero.
        assert_eq!(bch.log[2..].iter().filter(|&&l| l == 0).count(), 0);
        // Degree 192 and constant term 1.
        assert_eq!(FACTORS.iter().map(|f| f.ilog2()).sum::<u32>(), 192);
        assert_eq!(generator()[2] & 1, 1);
    }

    #[test]
    fn up_to_twelve_errors_anywhere_are_corrected() {
        let bch = Bch::new();
        let sent = codeword(&bch);
        let mut state = 371;
        for errors in 0..=CORRECTS {
            for trial in 0..4 {
                let mut received = sent.clone();
                let mut at = positions(&mut state, errors);
                // The first and the last bit of the frame, once.
                if trial == 0 && errors >= 2 {
                    (at[0], at[1]) = (0, LDPC_DATA_BITS - 1);
                    at.sort_unstable();
                    at.dedup();
                }
                for p in &at {
                    received[p / 8] ^= 0x80 >> (p % 8);
                }
                let corrected = bch.correct(&mut received);
                assert_eq!(corrected, Some(u32::try_from(at.len()).unwrap()));
                assert_eq!(received, sent);
            }
        }
    }

    #[test]
    fn more_errors_are_reported_and_the_frame_is_left_as_received() {
        let bch = Bch::new();
        let sent = codeword(&bch);
        let mut state = 372;
        for errors in [13, 14, 15, 20, 50, 400, 5000] {
            for _ in 0..4 {
                let mut received = sent.clone();
                for p in positions(&mut state, errors) {
                    received[p / 8] ^= 0x80 >> (p % 8);
                }
                let before = received.clone();
                assert_eq!(bch.correct(&mut received), None, "{errors} errors");
                assert_eq!(received, before);
            }
        }
    }
}
