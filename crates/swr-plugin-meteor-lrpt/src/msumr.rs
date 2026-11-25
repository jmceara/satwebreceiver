// SPDX-License-Identifier: GPL-3.0-or-later

//! MSU-MR image segments of the LRPT downlink (task 290): the segment header (LRPT-IMG-02,
//! LRPT-IMG-03) and the decompression of one segment, 14 blocks of 8 × 8 pixels coded as a
//! baseline JPEG scan (LRPT-IMG-04, LRPT-IMG-07, LRPT-IMG-08): Huffman decoding with the T.81
//! Annex K tables, a DC difference chained over the segment, dequantization by the table of the
//! segment's quality factor, zig-zag order, inverse DCT and the +128 level shift.
//!
//! The implementation is the project's own, written from ITU-T T.81 and the rows of
//! `docs/protocols/meteor-lrpt.md`; its test vectors come from libjpeg
//! (`tests/data/meteor-lrpt/tools/make-msumr-vectors.py`). Input is untrusted: every read is
//! bounded and a malformed segment is an error, never a panic.

use std::fmt;

use crate::protocol::{
    AC_CODE_COUNTS, AC_SYMBOLS, BLOCK_SIDE, BLOCKS_PER_SEGMENT, DAY_MS, DC_CODE_COUNTS, DC_SYMBOLS,
    SEGMENT_HEADER_OCTETS, SEGMENT_QFM, SEGMENT_WIDTH, SEGMENTS_PER_LINE, ZIGZAG,
    quantization_table,
};

/// Pixels of one decoded segment: 8 rows of 112, row after row.
pub const SEGMENT_PIXELS: usize = SEGMENT_WIDTH * BLOCK_SIDE;

/// The header of an MSU-MR segment, the first 14 octets of the packet's user data (LRPT-IMG-02).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SegmentHeader {
    /// Day field (0 on Meteor-M N2).
    pub day: u16,
    /// Milliseconds of the day.
    pub ms_of_day: u32,
    /// Microseconds field.
    pub microseconds: u16,
    /// Number of the first block (MCU) of the segment in its line: 0, 14, …, 182.
    pub mcu: u8,
    /// Quantization table field (0 for image data).
    pub qt: u8,
    /// DC and AC table fields, one nibble each (0 for image data).
    pub dc_ac: u8,
    /// `QFM` field (0xFFF0 for image data).
    pub qfm: u16,
    /// Quality factor that scales the quantization table.
    pub quality: u8,
}

impl SegmentHeader {
    /// Parses the header from the user data of a packet; `None` when shorter than 14 octets.
    #[must_use]
    pub fn parse(data: &[u8]) -> Option<Self> {
        let h = data.get(..SEGMENT_HEADER_OCTETS)?;
        Some(Self {
            day: u16::from_be_bytes([h[0], h[1]]),
            ms_of_day: u32::from_be_bytes([h[2], h[3], h[4], h[5]]),
            microseconds: u16::from_be_bytes([h[6], h[7]]),
            mcu: h[8],
            qt: h[9],
            dc_ac: h[10],
            qfm: u16::from_be_bytes([h[11], h[12]]),
            quality: h[13],
        })
    }

    /// Whether the table fields are those of an image segment (LRPT-IMG-03).
    #[must_use]
    pub fn is_image(&self) -> bool {
        self.qt == 0 && self.dc_ac == 0 && self.qfm == SEGMENT_QFM
    }

    /// Position of the segment in its line block (0…13), from its first block number; `None`
    /// when that number is not a multiple of 14 below 196.
    #[must_use]
    pub fn segment_index(&self) -> Option<usize> {
        let mcu = usize::from(self.mcu);
        (mcu % BLOCKS_PER_SEGMENT == 0 && mcu / BLOCKS_PER_SEGMENT < SEGMENTS_PER_LINE)
            .then_some(mcu / BLOCKS_PER_SEGMENT)
    }

    /// The segment time in milliseconds: the day field in days plus the milliseconds of the day.
    #[must_use]
    pub fn time_ms(&self) -> i64 {
        i64::from(self.day) * DAY_MS + i64::from(self.ms_of_day)
    }
}

/// Why a segment could not be decoded. Its pixels are then missing, never guessed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegmentError {
    /// The quality factor is outside 1…100.
    Quality,
    /// The data ended before the 14th block was complete.
    Truncated,
    /// A bit sequence that is not a code of the table.
    InvalidCode,
    /// A run of zeros or a coefficient beyond the 64th of a block.
    Overflow,
}

impl fmt::Display for SegmentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Quality => "quality factor outside 1..=100",
            Self::Truncated => "segment data ends inside a block",
            Self::InvalidCode => "invalid Huffman code",
            Self::Overflow => "coefficient beyond the end of a block",
        })
    }
}

impl std::error::Error for SegmentError {}

/// A canonical Huffman table (T.81 annex C and F.2.2.3): for each code length, the largest code,
/// the first code and where its symbols start.
#[derive(Clone, Debug)]
struct Huffman {
    /// Largest code of each length 1…16 (index 0 unused), −1 when the length has none.
    max_code: [i32; 17],
    /// First code of each length.
    min_code: [i32; 17],
    /// Index in `symbols` of the first code of each length.
    first: [usize; 17],
    symbols: &'static [u8],
}

impl Huffman {
    fn new(counts: &[u8; 16], symbols: &'static [u8]) -> Self {
        let mut max_code = [-1i32; 17];
        let mut min_code = [0i32; 17];
        let mut first = [0usize; 17];
        let mut code = 0i32;
        let mut index = 0usize;
        for (length, &count) in (1..=16).zip(counts.iter()) {
            first[length] = index;
            min_code[length] = code;
            if count > 0 {
                code += i32::from(count);
                index += usize::from(count);
                max_code[length] = code - 1;
            }
            code <<= 1;
        }
        Self {
            max_code,
            min_code,
            first,
            symbols,
        }
    }

    fn decode(&self, bits: &mut Bits<'_>) -> Result<u8, SegmentError> {
        let mut code = 0i32;
        for length in 1..=16 {
            code = (code << 1) | i32::from(bits.bit()?);
            if code <= self.max_code[length] {
                let offset = usize::try_from(code - self.min_code[length])
                    .map_err(|_| SegmentError::InvalidCode)?;
                return self
                    .symbols
                    .get(self.first[length] + offset)
                    .copied()
                    .ok_or(SegmentError::InvalidCode);
            }
        }
        Err(SegmentError::InvalidCode)
    }
}

/// Bits of the compressed data, most significant first.
struct Bits<'a> {
    data: &'a [u8],
    position: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> Result<u8, SegmentError> {
        let octet = self
            .data
            .get(self.position / 8)
            .ok_or(SegmentError::Truncated)?;
        let bit = (octet >> (7 - self.position % 8)) & 1;
        self.position += 1;
        Ok(bit)
    }

    /// `count` bits (at most 16) as an unsigned value.
    fn bits(&mut self, count: u8) -> Result<u16, SegmentError> {
        let mut value = 0u16;
        for _ in 0..count {
            value = (value << 1) | u16::from(self.bit()?);
        }
        Ok(value)
    }

    /// A value of `size` bits in the sign-magnitude form of T.81 (F.2.2.1, `EXTEND`).
    fn signed(&mut self, size: u8) -> Result<i32, SegmentError> {
        if size == 0 {
            return Ok(0);
        }
        if size > 16 {
            return Err(SegmentError::InvalidCode);
        }
        let value = i32::from(self.bits(size)?);
        Ok(if value < 1 << (size - 1) {
            value - (1 << size) + 1
        } else {
            value
        })
    }
}

/// `cos(kπ/16)` for k = 0…8, written out so that the transform gives the same result on every
/// platform (no library cosine).
const COS_16: [f64; 9] = [
    1.0,
    0.980_785_280_403_230_4,
    0.923_879_532_511_286_7,
    0.831_469_612_302_545_2,
    0.707_106_781_186_547_5,
    0.555_570_233_019_602_2,
    0.382_683_432_365_089_8,
    0.195_090_322_016_128_27,
    0.0,
];

/// `cos(mπ/16)` for any `m ≥ 0` from [`COS_16`].
fn cos_16(m: usize) -> f64 {
    let m = m % 32;
    let m = if m > 16 { 32 - m } else { m };
    if m <= 8 { COS_16[m] } else { -COS_16[16 - m] }
}

/// Decoder of MSU-MR segments. Its tables are built once; decoding allocates nothing.
#[derive(Clone, Debug)]
pub struct SegmentDecoder {
    dc: Huffman,
    ac: Huffman,
    /// `basis[x][u]` = `C(u) cos((2x + 1)uπ/16) / 2`, `C(0)` = 1/√2, else 1.
    basis: [[f64; 8]; 8],
}

impl Default for SegmentDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl SegmentDecoder {
    /// A decoder with the tables of LRPT-IMG-08.
    #[must_use]
    pub fn new() -> Self {
        let mut basis = [[0.0; 8]; 8];
        for (x, row) in basis.iter_mut().enumerate() {
            for (u, value) in row.iter_mut().enumerate() {
                let scale = if u == 0 { COS_16[4] } else { 1.0 };
                *value = scale * cos_16((2 * x + 1) * u) / 2.0;
            }
        }
        Self {
            dc: Huffman::new(&DC_CODE_COUNTS, &DC_SYMBOLS),
            ac: Huffman::new(&AC_CODE_COUNTS, &AC_SYMBOLS),
            basis,
        }
    }

    /// Decodes the compressed data of a segment (the user data after its 14-octet header) at
    /// quality factor `quality` into `out`: 8 rows of 112 pixels. On an error `out` holds
    /// whatever was written so far and must not be used.
    ///
    /// # Errors
    ///
    /// [`SegmentError`] when the quality factor is invalid or the data is malformed or short.
    pub fn decode(
        &self,
        quality: u8,
        data: &[u8],
        out: &mut [u8; SEGMENT_PIXELS],
    ) -> Result<(), SegmentError> {
        let table = quantization_table(quality).ok_or(SegmentError::Quality)?;
        let mut bits = Bits { data, position: 0 };
        let mut dc = 0i32;
        for block in 0..BLOCKS_PER_SEGMENT {
            let mut coefficients = [0i32; 64];
            let size = self.dc.decode(&mut bits)?;
            dc = dc.saturating_add(bits.signed(size)?);
            coefficients[0] = dc.saturating_mul(i32::from(table[0]));
            let mut k = 1usize;
            while k < 64 {
                let symbol = self.ac.decode(&mut bits)?;
                let (run, size) = (usize::from(symbol >> 4), symbol & 0x0F);
                if size == 0 {
                    if run == 15 {
                        k += 16;
                        if k > 64 {
                            return Err(SegmentError::Overflow);
                        }
                        continue;
                    }
                    break; // End of block.
                }
                k += run;
                if k > 63 {
                    return Err(SegmentError::Overflow);
                }
                let value = bits.signed(size)?;
                coefficients[usize::from(ZIGZAG[k])] = value.saturating_mul(i32::from(table[k]));
                k += 1;
            }
            self.inverse_dct(&coefficients, block, out);
        }
        Ok(())
    }

    /// Inverse DCT of one block (raster-order coefficients) into its place in the segment.
    fn inverse_dct(&self, coefficients: &[i32; 64], block: usize, out: &mut [u8; SEGMENT_PIXELS]) {
        // Rows: tmp[v][x] = Σu basis[x][u] F[v][u]; then columns: f[y][x] = Σv basis[y][v] tmp[v][x].
        let mut tmp = [[0.0f64; 8]; 8];
        for (v, row) in tmp.iter_mut().enumerate() {
            let line = &coefficients[v * 8..v * 8 + 8];
            if line.iter().all(|&c| c == 0) {
                continue;
            }
            for (x, value) in row.iter_mut().enumerate() {
                *value = self.basis[x]
                    .iter()
                    .zip(line)
                    .map(|(b, &c)| b * f64::from(c))
                    .sum();
            }
        }
        for y in 0..BLOCK_SIDE {
            for x in 0..BLOCK_SIDE {
                let value: f64 = (0..8).map(|v| self.basis[y][v] * tmp[v][x]).sum();
                out[y * SEGMENT_WIDTH + block * BLOCK_SIDE + x] = level(value);
            }
        }
    }
}

/// A sample of the transform shifted by +128, rounded and limited to 0…255.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn level(value: f64) -> u8 {
    // The clamp makes the conversion exact.
    (value + 128.0).round().clamp(0.0, 255.0) as u8
}
