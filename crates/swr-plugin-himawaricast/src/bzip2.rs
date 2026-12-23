// SPDX-License-Identifier: GPL-3.0-or-later

//! Decompression of bzip2 files (task 369, row HC-FILE-01 of `docs/protocols/himawaricast.md`).
//!
//! Written for the project from the format: bit-packed blocks of up to 900 000 octets, each a
//! Burrows-Wheeler transform coded by a move-to-front list, zero runs and up to six Huffman tables
//! that change every 50 symbols. The broadcast packs several streams one after the other in a file.
//! Every block and stream checksum is verified: a file that decodes is the file that was compressed.
//! No partial output is delivered. The input is never trusted: any octets give a file or an error.

/// Start of a block: the digits of pi.
const BLOCK_MAGIC: u64 = 0x3141_5926_5359;
/// End of a stream: the digits of its square root.
const END_MAGIC: u64 = 0x1772_4538_5090;
/// Octets of a block per level.
const LEVEL_OCTETS: usize = 100_000;
/// Longest Huffman code of the format, bits.
const MAX_CODE_BITS: u32 = 20;
/// Symbols coded with one table before the next selector.
const GROUP_SYMBOLS: usize = 50;
/// Most symbols of a block's alphabet: 2 run digits, 255 list positions and the end.
const MAX_SYMBOLS: usize = 258;

/// Why a file is not decompressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bzip2Error {
    /// It ends before its end mark.
    Truncated,
    /// It is not bzip2, or its structure is impossible.
    Malformed,
    /// A block or stream does not match its checksum.
    Checksum,
    /// It decompresses to more than the bound given.
    TooLarge,
    /// It uses the randomized blocks of versions before 0.9.5, which no current program writes.
    Randomized,
}

impl std::fmt::Display for Bzip2Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Truncated => "the file ends early",
            Self::Malformed => "the file is not valid bzip2",
            Self::Checksum => "a checksum does not match",
            Self::TooLarge => "the file is larger than accepted",
            Self::Randomized => "the file uses obsolete randomized blocks",
        })
    }
}

impl std::error::Error for Bzip2Error {}

struct Bits<'a> {
    data: &'a [u8],
    next: usize,
    held: u64,
    count: u32,
}

impl Bits<'_> {
    /// Up to 32 bits, most significant first.
    fn take(&mut self, bits: u32) -> Result<u32, Bzip2Error> {
        while self.count < bits {
            let octet = *self.data.get(self.next).ok_or(Bzip2Error::Truncated)?;
            self.next += 1;
            self.held = (self.held << 8) | u64::from(octet);
            self.count += 8;
        }
        self.count -= bits;
        let value = (self.held >> self.count) & ((1 << bits) - 1);
        u32::try_from(value).map_err(|_| Bzip2Error::Malformed)
    }

    fn flag(&mut self) -> Result<bool, Bzip2Error> {
        Ok(self.take(1)? == 1)
    }

    fn size(&mut self, bits: u32) -> Result<usize, Bzip2Error> {
        usize::try_from(self.take(bits)?).map_err(|_| Bzip2Error::Malformed)
    }

    fn magic(&mut self) -> Result<u64, Bzip2Error> {
        Ok((u64::from(self.take(24)?) << 24) | u64::from(self.take(24)?))
    }

    /// Drops the bits up to the next octet.
    fn align(&mut self) {
        self.count -= self.count % 8;
    }

    fn at_end(&self) -> bool {
        self.count == 0 && self.next == self.data.len()
    }
}

/// The CRC-32 of the format: polynomial `0x04C11DB7`, most significant bit first.
const CRC: [u32; 256] = {
    let mut table = [0_u32; 256];
    let mut i = 0_u32;
    while i < 256 {
        let mut value = i << 24;
        let mut bit = 0;
        while bit < 8 {
            value = if value & 0x8000_0000 == 0 {
                value << 1
            } else {
                (value << 1) ^ 0x04C1_1DB7
            };
            bit += 1;
        }
        table[i as usize] = value;
        i += 1;
    }
    table
};

fn crc_step(crc: u32, octet: u8) -> u32 {
    (crc << 8) ^ CRC[usize::from(crc.to_be_bytes()[0] ^ octet)]
}

/// A canonical Huffman code.
struct Code {
    /// Per length: the first code, the number of codes, and the index of its first symbol.
    first: [u32; MAX_CODE_BITS as usize + 1],
    count: [u32; MAX_CODE_BITS as usize + 1],
    index: [usize; MAX_CODE_BITS as usize + 1],
    symbols: Vec<u16>,
}

impl Code {
    fn new(lengths: &[u32]) -> Result<Self, Bzip2Error> {
        let mut code = Self {
            first: [0; MAX_CODE_BITS as usize + 1],
            count: [0; MAX_CODE_BITS as usize + 1],
            index: [0; MAX_CODE_BITS as usize + 1],
            symbols: Vec::with_capacity(lengths.len()),
        };
        let mut next = 0_u32;
        for bits in 1..=MAX_CODE_BITS {
            let at = bits as usize;
            next <<= 1;
            code.first[at] = next;
            code.index[at] = code.symbols.len();
            for (symbol, _) in lengths.iter().enumerate().filter(|(_, l)| **l == bits) {
                code.symbols
                    .push(u16::try_from(symbol).map_err(|_| Bzip2Error::Malformed)?);
                code.count[at] += 1;
            }
            next += code.count[at];
            // More codes than the length has room for.
            if next > 1 << bits {
                return Err(Bzip2Error::Malformed);
            }
        }
        Ok(code)
    }

    fn read(&self, bits: &mut Bits<'_>) -> Result<u16, Bzip2Error> {
        let mut value = 0;
        for length in 1..=MAX_CODE_BITS as usize {
            value = (value << 1) | bits.take(1)?;
            if let Some(offset) = value.checked_sub(self.first[length])
                && offset < self.count[length]
            {
                return Ok(self.symbols[self.index[length] + offset as usize]);
            }
        }
        Err(Bzip2Error::Malformed)
    }
}

/// The octets used by the block, in order: the initial move-to-front list.
fn read_alphabet(bits: &mut Bits<'_>) -> Result<Vec<u8>, Bzip2Error> {
    let ranges = bits.take(16)?;
    let mut alphabet = Vec::with_capacity(256);
    for high in 0..16_u8 {
        if ranges & (0x8000 >> high) == 0 {
            continue;
        }
        let used = bits.take(16)?;
        alphabet.extend(
            (0..16_u8)
                .filter(|low| used & (0x8000 >> low) != 0)
                .map(|low| high << 4 | low),
        );
    }
    if alphabet.is_empty() {
        return Err(Bzip2Error::Malformed);
    }
    Ok(alphabet)
}

fn read_selectors(bits: &mut Bits<'_>, tables: usize) -> Result<Vec<u8>, Bzip2Error> {
    let count = bits.size(15)?;
    if count == 0 {
        return Err(Bzip2Error::Malformed);
    }
    let mut order: Vec<u8> = (0..6).take(tables).collect();
    let mut selectors = Vec::with_capacity(count);
    for _ in 0..count {
        let mut position = 0;
        while bits.flag()? {
            position += 1;
            if position >= tables {
                return Err(Bzip2Error::Malformed);
            }
        }
        order[..=position].rotate_right(1);
        selectors.push(order[0]);
    }
    Ok(selectors)
}

fn read_code(bits: &mut Bits<'_>, symbols: usize) -> Result<Code, Bzip2Error> {
    let mut length = bits.take(5)?;
    let mut lengths = [0_u32; MAX_SYMBOLS];
    for slot in &mut lengths[..symbols] {
        loop {
            if !(1..=MAX_CODE_BITS).contains(&length) {
                return Err(Bzip2Error::Malformed);
            }
            if !bits.flag()? {
                break;
            }
            if bits.flag()? {
                length -= 1;
            } else {
                length += 1;
            }
        }
        *slot = length;
    }
    Code::new(&lengths[..symbols])
}

/// Reads the symbols of a block into the last column of its transform.
fn read_column(bits: &mut Bits<'_>, column: &mut Vec<u32>, limit: usize) -> Result<(), Bzip2Error> {
    let mut list = read_alphabet(bits)?;
    let symbols = list.len() + 2;
    let tables = bits.size(3)?;
    if !(2..=6).contains(&tables) {
        return Err(Bzip2Error::Malformed);
    }
    let selectors = read_selectors(bits, tables)?;
    let codes = (0..tables)
        .map(|_| read_code(bits, symbols))
        .collect::<Result<Vec<_>, _>>()?;
    column.clear();
    let (mut run, mut weight) = (0_usize, 1_usize);
    for &selector in &selectors {
        let code = &codes[usize::from(selector)];
        for _ in 0..GROUP_SYMBOLS {
            let symbol = usize::from(code.read(bits)?);
            if symbol < 2 {
                // A digit of a run of the first octet of the list, in bijective base 2.
                run = run.saturating_add(weight.saturating_mul(symbol + 1));
                weight = weight.saturating_mul(2);
                if run > limit {
                    return Err(Bzip2Error::Malformed);
                }
                continue;
            }
            if run > 0 {
                if column.len() + run > limit {
                    return Err(Bzip2Error::Malformed);
                }
                column.resize(column.len() + run, u32::from(list[0]));
                (run, weight) = (0, 1);
            }
            if symbol == symbols - 1 {
                return Ok(());
            }
            if column.len() == limit {
                return Err(Bzip2Error::Malformed);
            }
            list[..symbol].rotate_right(1);
            column.push(u32::from(list[0]));
        }
    }
    Err(Bzip2Error::Malformed)
}

/// Undoes the transform and the run-length coding of a block; appends the octets to `output` and
/// returns their checksum.
fn write_block(
    column: &mut [u32],
    origin: usize,
    output: &mut Vec<u8>,
    limit: usize,
) -> Result<u32, Bzip2Error> {
    if origin >= column.len() {
        return Err(Bzip2Error::Malformed);
    }
    let mut starts = [0_u32; 256];
    for &entry in column.iter() {
        starts[(entry & 0xFF) as usize] += 1;
    }
    let mut total = 0;
    for start in &mut starts {
        total += std::mem::replace(start, total);
    }
    // The low 8 bits keep the last column, the high 24 the row that follows each row.
    for row in 0..column.len() {
        let slot = &mut starts[(column[row] & 0xFF) as usize];
        column[*slot as usize] |= u32::try_from(row).map_err(|_| Bzip2Error::Malformed)? << 8;
        *slot += 1;
    }
    let mut row = (column[origin] >> 8) as usize;
    let mut crc = u32::MAX;
    let (mut previous, mut equal) = (None, 0);
    for _ in 0..column.len() {
        let entry = column[row];
        row = (entry >> 8) as usize;
        let octet = entry.to_le_bytes()[0];
        // Four equal octets are followed by the number of further ones.
        let copies = if equal == 4 {
            equal = 0;
            let value = previous.take().unwrap_or(0);
            for _ in 0..octet {
                output.push(value);
                crc = crc_step(crc, value);
            }
            0
        } else {
            equal = if previous == Some(octet) {
                equal + 1
            } else {
                1
            };
            previous = Some(octet);
            1
        };
        if copies == 1 {
            output.push(octet);
            crc = crc_step(crc, octet);
        }
        if output.len() > limit {
            return Err(Bzip2Error::TooLarge);
        }
    }
    Ok(!crc)
}

/// Decompresses a whole file, of one stream or several, to at most `limit` octets.
///
/// # Errors
///
/// [`Bzip2Error`]; nothing of a file that fails is delivered.
pub fn decompress(data: &[u8], limit: usize) -> Result<Vec<u8>, Bzip2Error> {
    let mut bits = Bits {
        data,
        next: 0,
        held: 0,
        count: 0,
    };
    let mut output = Vec::new();
    let mut column = Vec::new();
    loop {
        if bits.take(24)? != u32::from_be_bytes([0, b'B', b'Z', b'h']) {
            return Err(Bzip2Error::Malformed);
        }
        let level = bits
            .size(8)?
            .checked_sub(usize::from(b'0'))
            .filter(|l| (1..=9).contains(l))
            .ok_or(Bzip2Error::Malformed)?;
        let mut combined = 0_u32;
        loop {
            match bits.magic()? {
                BLOCK_MAGIC => {
                    let checksum = bits.take(32)?;
                    if bits.flag()? {
                        return Err(Bzip2Error::Randomized);
                    }
                    let origin = bits.size(24)?;
                    read_column(&mut bits, &mut column, level * LEVEL_OCTETS)?;
                    if write_block(&mut column, origin, &mut output, limit)? != checksum {
                        return Err(Bzip2Error::Checksum);
                    }
                    combined = combined.rotate_left(1) ^ checksum;
                }
                END_MAGIC => {
                    if bits.take(32)? != combined {
                        return Err(Bzip2Error::Checksum);
                    }
                    break;
                }
                _ => return Err(Bzip2Error::Malformed),
            }
        }
        bits.align();
        if bits.at_end() {
            return Ok(output);
        }
    }
}
