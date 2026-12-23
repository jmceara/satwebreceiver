// SPDX-License-Identifier: GPL-3.0-or-later

//! What a DVB-S2 frame looks like on the carrier: the header, the pilots and the scrambling
//! (ETSI EN 302 307-1 V1.4.1, clause 5.5).

use std::f32::consts::FRAC_1_SQRT_2;

use rustfft::num_complex::Complex32;

/// Symbols of a slot, and of the header.
pub(super) const SLOT: usize = 90;
/// Symbols of a pilot block.
pub(super) const PILOT: usize = 36;
/// Slots between two pilot blocks.
const SLOTS_BETWEEN_PILOTS: usize = 16;
/// Symbols of the start-of-frame word (clause 5.5.2.1), most significant bit first.
pub(super) const SOF_SYMBOLS: usize = 26;
const SOF: u32 = 0x018D_2E82;
/// The word that scrambles the header code (clause 5.5.2.4).
const PLS_SCRAMBLING: u64 =
    0b0111_0001_1001_1101_1000_0011_1100_1001_0101_0011_0100_0010_0010_1101_1111_1010;
/// The rows that generate the header code (clause 5.5.2.4), first bit most significant.
const PLS_ROWS: [u32; 6] = [
    0x5555_5555,
    0x3333_3333,
    0x0F0F_0F0F,
    0x00FF_00FF,
    0x0000_FFFF,
    0xFFFF_FFFF,
];
/// Slots of a dummy frame.
const DUMMY_SLOTS: usize = 36;

/// What the header of a frame says (clause 5.5.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// Modulation and code, 0…31 (table 12).
    pub modcod: u8,
    /// Frames of 16 200 bits instead of 64 800.
    pub short_frames: bool,
    /// The frame has pilot blocks.
    pub pilots: bool,
}

/// Bits per symbol of a modulation and the name of its codes.
const MODULATIONS: [(&str, u8, &[&str]); 4] = [
    (
        "QPSK",
        2,
        &[
            "1/4", "1/3", "2/5", "1/2", "3/5", "2/3", "3/4", "4/5", "5/6", "8/9", "9/10",
        ],
    ),
    ("8PSK", 3, &["3/5", "2/3", "3/4", "5/6", "8/9", "9/10"]),
    ("16APSK", 4, &["2/3", "3/4", "4/5", "5/6", "8/9", "9/10"]),
    ("32APSK", 5, &["3/4", "4/5", "5/6", "8/9", "9/10"]),
];

impl Header {
    /// The header with this number, 0…127: the seven bits of the header code.
    #[must_use]
    pub fn from_code(code: u8) -> Self {
        Self {
            modcod: code >> 2 & 31,
            short_frames: code & 0b10 != 0,
            pilots: code & 1 != 0,
        }
    }

    /// The seven bits of the header code.
    #[must_use]
    pub fn code(self) -> u8 {
        self.modcod << 2 | u8::from(self.short_frames) << 1 | u8::from(self.pilots)
    }

    /// Modulation, bits per symbol and code; `None` for dummy frames and reserved values.
    fn modulation(self) -> Option<(&'static str, u8, &'static str)> {
        let mut index = usize::from(self.modcod).checked_sub(1)?;
        for (name, bits, codes) in MODULATIONS {
            if let Some(code) = codes.get(index) {
                return Some((name, bits, code));
            }
            index -= codes.len();
        }
        None
    }

    /// Slots after the header; `None` for reserved values.
    fn slots(self) -> Option<usize> {
        if self.modcod == 0 {
            return Some(DUMMY_SLOTS);
        }
        let coded_bits = if self.short_frames { 16_200 } else { 64_800 };
        self.modulation()
            .map(|(_, bits, _)| coded_bits / usize::from(bits) / SLOT)
    }

    /// Symbols of the whole frame, header included; `None` for reserved values.
    #[must_use]
    pub fn symbols(self) -> Option<usize> {
        let slots = self.slots()?;
        // A dummy frame has no pilots, whatever its header says.
        let pilots = if self.pilots && self.modcod != 0 {
            (slots - 1) / SLOTS_BETWEEN_PILOTS * PILOT
        } else {
            0
        };
        Some((slots + 1) * SLOT + pilots)
    }

    /// Whether the receiver gives soft bits for these frames: QPSK, 64 800 bits, with pilots.
    #[must_use]
    pub fn is_supported(self) -> bool {
        (1..=11).contains(&self.modcod) && !self.short_frames && self.pilots
    }
}

impl std::fmt::Display for Header {
    /// For example `QPSK 3/5, normal frames, pilots`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.modulation() {
            Some((name, _, code)) => write!(f, "{name} {code}")?,
            None if self.modcod == 0 => return f.write_str("dummy frames"),
            None => return write!(f, "reserved mode {}", self.modcod),
        }
        f.write_str(if self.short_frames {
            ", short frames"
        } else {
            ", normal frames"
        })?;
        f.write_str(if self.pilots {
            ", pilots"
        } else {
            ", no pilots"
        })
    }
}

/// The 64 scrambled bits of the header code, first bit most significant (clause 5.5.2.4).
#[must_use]
pub(super) fn header_word(header: Header) -> u64 {
    let code = header.code();
    let word = PLS_ROWS
        .iter()
        .enumerate()
        .filter(|(row, _)| code >> (6 - row) & 1 == 1)
        .fold(0, |word, (_, bits)| word ^ bits);
    // Each bit is sent twice; the second is inverted when the last bit of the code is 1.
    let second = if code & 1 == 1 { !word } else { word };
    let spread = (0..32).fold(0_u64, |spread, i| {
        let at = 31 - i;
        spread << 2 | u64::from(word >> at & 1) << 1 | u64::from(second >> at & 1)
    });
    spread ^ PLS_SCRAMBLING
}

/// The 90 symbols of a header (clause 5.5.2: a rotation of 90 degrees between successive symbols).
#[must_use]
pub(super) fn header_symbols(header: Header) -> [Complex32; SLOT] {
    let word = header_word(header);
    std::array::from_fn(|i| {
        let bit = if i < SOF_SYMBOLS {
            SOF >> (SOF_SYMBOLS - 1 - i) & 1 == 1
        } else {
            word >> (SLOT - 1 - i) & 1 == 1
        };
        let level = if bit { -FRAC_1_SQRT_2 } else { FRAC_1_SQRT_2 };
        // The first symbol is number 1, odd.
        if i % 2 == 0 {
            Complex32::new(level, level)
        } else {
            Complex32::new(-level, level)
        }
    })
}

/// The scrambling of the symbols after a header, as quarter turns, for the code `n = 0` that
/// broadcast services use (clause 5.5.4).
#[must_use]
pub(super) fn scrambling(symbols: usize) -> Vec<u8> {
    const PERIOD: usize = (1 << 18) - 1;
    // Bit 0 is the value of the sequence now, bit 17 the one 17 steps later.
    let (mut x, mut y) = (1_u32, (1_u32 << 18) - 1);
    let sequence: Vec<u8> = (0..PERIOD)
        .map(|_| {
            let z = (x ^ y) & 1;
            let next_x = (x >> 7 ^ x) & 1;
            let next_y = (y >> 10 ^ y >> 7 ^ y >> 5 ^ y) & 1;
            x = x >> 1 | next_x << 17;
            y = y >> 1 | next_y << 17;
            u8::from(z == 1)
        })
        .collect();
    (0..symbols)
        .map(|i| 2 * sequence[(i + 131_072) % PERIOD] + sequence[i % PERIOD])
        .collect()
}

/// A symbol turned by a number of quarter turns.
#[must_use]
pub(super) fn quarter_turns(symbol: Complex32, turns: u8) -> Complex32 {
    match turns & 3 {
        0 => symbol,
        1 => Complex32::new(-symbol.im, symbol.re),
        2 => Complex32::new(-symbol.re, -symbol.im),
        _ => Complex32::new(symbol.im, -symbol.re),
    }
}

/// A pilot symbol before the scrambling.
pub(super) const PILOT_SYMBOL: Complex32 = Complex32 {
    re: FRAC_1_SQRT_2,
    im: FRAC_1_SQRT_2,
};

/// First symbol of each pilot block of a frame of 360 slots, counted from the frame start.
pub(super) fn pilot_starts(slots: usize) -> impl Iterator<Item = usize> {
    (1..=(slots - 1) / SLOTS_BETWEEN_PILOTS)
        .map(|block| SLOT + block * SLOTS_BETWEEN_PILOTS * SLOT + (block - 1) * PILOT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(modcod: u8, short_frames: bool, pilots: bool) -> Header {
        Header {
            modcod,
            short_frames,
            pilots,
        }
    }

    #[test]
    fn frame_lengths_and_names_follow_the_tables() {
        for (h, symbols, name) in [
            (
                header(5, false, true),
                33_282,
                "QPSK 3/5, normal frames, pilots",
            ),
            (
                header(5, false, false),
                32_490,
                "QPSK 3/5, normal frames, no pilots",
            ),
            (
                header(11, true, true),
                8_370,
                "QPSK 9/10, short frames, pilots",
            ),
            (
                header(12, false, true),
                22_194,
                "8PSK 3/5, normal frames, pilots",
            ),
            (
                header(23, false, true),
                16_686,
                "16APSK 9/10, normal frames, pilots",
            ),
            (
                header(28, false, false),
                13_050,
                "32APSK 9/10, normal frames, no pilots",
            ),
            (header(0, false, true), 3_330, "dummy frames"),
        ] {
            assert_eq!(h.symbols(), Some(symbols), "{h}");
            assert_eq!(h.to_string(), name);
        }
        assert_eq!(header(29, false, true).symbols(), None);
        assert_eq!(header(31, false, true).to_string(), "reserved mode 31");
        let supported = (0..128).filter(|&c| Header::from_code(c).is_supported());
        assert_eq!(supported.count(), 11);
        assert!((0..128).all(|c| Header::from_code(c).code() == c));
        let starts: Vec<_> = pilot_starts(360).collect();
        assert_eq!(
            (starts.len(), starts[0], starts[21]),
            (22, 1530, 1530 + 21 * 1476)
        );
    }

    #[test]
    fn header_words_are_far_apart_and_match_a_word_worked_by_hand() {
        // Code 0: the scrambling word alone.
        assert_eq!(header_word(Header::from_code(0)), 0x719D_83C9_5342_2DFA);
        // MODCOD 5 with pilots, code 0010101: the third row (0000 1111 ...) and the fifth (sixteen
        // zeros, sixteen ones) give 0F0F F0F0; then 0 becomes 01 and 1 becomes 10.
        assert_eq!(
            header_word(header(5, false, true)) ^ PLS_SCRAMBLING,
            0x55AA_55AA_AA55_AA55
        );
        for a in 0..128 {
            for b in 0..a {
                let distance = (header_word(Header::from_code(a))
                    ^ header_word(Header::from_code(b)))
                .count_ones();
                assert!(distance >= 32, "{a} {b}: {distance}");
            }
        }
    }

    #[test]
    fn successive_header_symbols_are_a_quarter_turn_apart() {
        let symbols = header_symbols(header(5, false, true));
        // The word 0x18D2E82 starts 0110: symbols 1 to 4.
        let a = FRAC_1_SQRT_2;
        let expected = [(a, a), (a, -a), (-a, -a), (-a, a)];
        for (symbol, (re, im)) in symbols.iter().zip(expected) {
            assert_eq!((symbol.re, symbol.im), (re, im));
        }
        for pair in symbols.windows(2) {
            let turn = pair[1] * pair[0].conj();
            assert!(turn.re.abs() < 1e-6 && (turn.im.abs() - 1.0).abs() < 1e-6);
        }
    }

    #[test]
    fn the_scrambling_starts_as_its_recurrences_say() {
        // Written again directly from clause 5.5.4, on whole sequences instead of registers.
        let period = (1 << 18) - 1;
        let (mut x, mut y) = (vec![0_u8; period], vec![1_u8; period]);
        x[0] = 1;
        for i in 0..period - 18 {
            x[i + 18] = x[i + 7] ^ x[i];
            y[i + 18] = y[i + 10] ^ y[i + 7] ^ y[i + 5] ^ y[i];
        }
        let z: Vec<u8> = x.iter().zip(&y).map(|(x, y)| x ^ y).collect();
        let expected: Vec<u8> = (0..33_192)
            .map(|i| 2 * z[(i + 131_072) % period] + z[i])
            .collect();
        assert_eq!(scrambling(33_192), expected);
        // Both sequences have the full period, so half of each is ones.
        assert_eq!(x.iter().map(|&b| u32::from(b)).sum::<u32>(), 1 << 17);
        assert_eq!(y.iter().map(|&b| u32::from(b)).sum::<u32>(), 1 << 17);
    }
}
