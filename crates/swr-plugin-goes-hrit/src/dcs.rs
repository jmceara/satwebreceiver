// SPDX-License-Identifier: GPL-3.0-or-later

//! The decoder of the GOES DCS file of the HRIT broadcast (task 377, LRIT file type 130, internal
//! type `DCSH`): the data field of the file is split into blocks, each DCP message block is
//! checked and decoded into a [`DcsMessage`], the blocks of missed messages are counted. The byte
//! layout is in `docs/protocols/goes-dcs.md`.
//!
//! The design was learned from the DCS handler of goestools (Pieter Noordhuis, BSD-2-Clause) and
//! its fork by Carl Reinemann, see `THIRD-PARTY-NOTICES.md`; the code is our own.
//!
//! A pure function over bytes: no I/O, no panics on any input, nothing allocated beyond a small
//! multiple of the file. A truncated file, a bad length, a block with a wrong CRC and an unknown
//! block type are counted and never stop the rest of the file from being read, except that a bad
//! block length ends the file (nothing after it can be located). The old LRIT DCS format that ended
//! in 2019 does not start with the `DCSH` marker and is refused as not parsed.

/// Octets of the file header.
const FILE_HEADER: usize = 64;
/// Octets of the header of a DCP message block, after the block identifier and length.
const DCP_HEADER: usize = 36;
/// Octets of the header of a missed message block, after the block identifier and length.
const MISSED_HEADER: usize = 24;
/// Octets of the block identifier and length.
const BLOCK_PREFIX: usize = 3;
/// Octets of the CRC at the end of a block.
const BLOCK_CRC: usize = 2;
/// Octets of the CRC at the end of the file.
const FILE_CRC: usize = 4;
/// The smallest block: identifier, length and CRC.
const MIN_BLOCK: usize = BLOCK_PREFIX + BLOCK_CRC;

/// Block identifier of a DCP message.
pub const BLOCK_DCP: u8 = 1;
/// Block identifier of a missed message.
pub const BLOCK_MISSED: u8 = 2;
/// The internal type of the file, at octet 44 of its header.
pub const FILE_TYPE: &[u8; 4] = b"DCSH";

/// The modulation index of the carrier of a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modulation {
    /// Nominal index.
    Normal,
    /// High index.
    High,
    /// Low index.
    Low,
    /// Not reported.
    Unknown,
}

impl Modulation {
    /// Stable lower-case name (the `modulation` column).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::High => "high",
            Self::Low => "low",
            Self::Unknown => "unknown",
        }
    }
}

/// One DCP message of a DCS file.
#[derive(Clone, Debug, PartialEq)]
pub struct DcsMessage {
    /// Sequence number of the block (24 bits).
    pub sequence: u32,
    /// Data rate in baud (100, 300 or 1200); `None` when the file does not define it.
    pub baud: Option<u16>,
    /// The platform follows certification standard 2.
    pub cs2: bool,
    /// The ground system saw parity errors in the message.
    pub parity_errors: bool,
    /// The message ended without an end-of-transmission character.
    pub no_eot: bool,
    /// Flags of an abnormally received message (see [`arm_flags`]).
    pub arm: u8,
    /// The platform (DCP) address as corrected by the ground system.
    pub address: u32,
    /// Start of the carrier, milliseconds since the epoch (UTC).
    pub carrier_start_ms: Option<i64>,
    /// End of the message, milliseconds since the epoch (UTC).
    pub carrier_end_ms: Option<i64>,
    /// Signal strength, dBm EIRP.
    pub signal_dbm: f64,
    /// Frequency offset, Hz.
    pub freq_offset_hz: f64,
    /// Phase noise, degrees RMS.
    pub phase_noise_deg: f64,
    /// Share of the message with good phase, percent.
    pub good_phase_percent: f64,
    /// Modulation index.
    pub modulation: Modulation,
    /// Channel number (10 bits).
    pub channel: u16,
    /// Spacecraft code of the channel word: 1 East, 2 West, 3 Central, 4 Test.
    pub spacecraft: u8,
    /// Two-letter code of the ground system that received it.
    pub source: String,
    /// The message as received, parity bit still set. The first octet is a message type code, not
    /// platform data.
    pub data: Vec<u8>,
}

impl DcsMessage {
    /// The address as eight upper-case hexadecimal digits.
    #[must_use]
    pub fn address_hex(&self) -> String {
        format!("{:08X}", self.address)
    }

    /// Name of the spacecraft code; empty when the file does not report one.
    #[must_use]
    pub fn spacecraft_name(&self) -> &'static str {
        match self.spacecraft {
            1 => "GOES-East",
            2 => "GOES-West",
            3 => "GOES-Central",
            4 => "GOES-Test",
            _ => "",
        }
    }

    /// The message type code: the low six bits of the first octet.
    #[must_use]
    pub fn type_code(&self) -> Option<u8> {
        self.data.first().map(|b| b & 0x3f)
    }

    /// The printable form of the platform data (everything after the type code): the parity bit is
    /// removed, carriage return, line feed and tab are kept, every other control character becomes
    /// `?`. Pseudo-binary messages (six data bits per character) are shown as the characters that
    /// carry them; decoding them is the business of the platform's own network.
    #[must_use]
    pub fn text(&self) -> String {
        self.data
            .iter()
            .skip(1)
            .map(|&b| match b & 0x7f {
                c @ (b'\r' | b'\n' | b'\t') => char::from(c),
                c if c < 0x20 || c == 0x7f => '?',
                c => char::from(c),
            })
            .collect()
    }
}

/// The meaning of the bits of [`DcsMessage::arm`], low bit first.
const ARM_NAMES: [&str; 7] = [
    "address corrected",
    "address uncorrectable",
    "address invalid",
    "PDT incomplete",
    "timing error",
    "unexpected message",
    "wrong channel",
];

/// The names of the flags set in `arm`.
#[must_use]
pub fn arm_flags(arm: u8) -> Vec<&'static str> {
    ARM_NAMES
        .iter()
        .enumerate()
        .filter(|(i, _)| arm & (1 << i) != 0)
        .map(|(_, n)| *n)
        .collect()
}

/// A block of a message that was not received: the platform and the window in which it was due.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissedMessage {
    /// The platform address.
    pub address: u32,
    /// Start of the window, milliseconds since the epoch.
    pub window_start_ms: Option<i64>,
    /// End of the window, milliseconds since the epoch.
    pub window_end_ms: Option<i64>,
}

/// What reading one file found besides its messages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ParseStats {
    /// Blocks located (whatever their content).
    pub blocks: u32,
    /// DCP message blocks whose CRC did not match (counted, not decoded).
    pub crc_errors: u32,
    /// Blocks of an identifier that is neither a DCP message nor a missed message.
    pub unknown_blocks: u32,
    /// Blocks too short for their header.
    pub malformed_blocks: u32,
    /// The file ended inside a block, or a block length was impossible: the rest was not read.
    pub truncated: bool,
}

/// A decoded DCS file.
#[derive(Clone, Debug, PartialEq)]
pub struct DcsFile {
    /// The name in the file header.
    pub name: String,
    /// The source code in the file header.
    pub source: String,
    /// The CRC of the file header matched.
    pub header_crc_ok: bool,
    /// The CRC of the whole file matched.
    pub file_crc_ok: bool,
    /// The size written in the header equals the size of the data.
    pub size_ok: bool,
    /// The DCP messages whose block CRC matched, in file order.
    pub messages: Vec<DcsMessage>,
    /// The missed messages with a matching block CRC.
    pub missed: Vec<MissedMessage>,
    /// What the blocks held besides the messages.
    pub stats: ParseStats,
}

/// Why a data field is not a DCS file of the format decoded here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotDcs {
    /// Shorter than the file header and its CRC.
    TooShort,
    /// The internal type is not `DCSH`: the old LRIT DCS format, or something else.
    WrongType,
}

fn le16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn le32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// CRC-32 (IEEE, as in zlib).
#[must_use]
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// CRC-16/CCITT-FALSE (polynomial `0x1021`, initial value `0xFFFF`).
#[must_use]
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &byte in data {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// Days since 1970-01-01 of January 1st of `year` (proleptic Gregorian).
fn days_to_january_first(year: i64) -> i64 {
    let y = year - 1;
    365 * (year - 1970) + (y / 4 - y / 100 + y / 400) - (1969 / 4 - 1969 / 100 + 1969 / 400)
}

fn is_leap(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// The time of the seven octets of a BCD stamp `YYDDDHHMMSSmmm`, least significant digit first, as
/// milliseconds since the epoch; `None` when a digit or a field is out of range.
#[must_use]
pub fn bcd_time_ms(p: &[u8]) -> Option<i64> {
    let p = p.get(..7)?;
    let mut d = [0_i64; 14];
    for (i, &byte) in p.iter().enumerate() {
        d[2 * i] = i64::from(byte & 0x0f);
        d[2 * i + 1] = i64::from(byte >> 4);
    }
    if d.iter().any(|&v| v > 9) {
        return None;
    }
    let ms = d[2] * 100 + d[1] * 10 + d[0];
    let sec = d[4] * 10 + d[3];
    let min = d[6] * 10 + d[5];
    let hour = d[8] * 10 + d[7];
    let doy = d[11] * 100 + d[10] * 10 + d[9];
    let year = 2000 + d[13] * 10 + d[12];
    let days_in_year = if is_leap(year) { 366 } else { 365 };
    if doy < 1 || doy > days_in_year || hour > 23 || min > 59 || sec > 60 {
        return None;
    }
    let days = days_to_january_first(year) + doy - 1;
    Some(((days * 24 + hour) * 60 + min) * 60_000 + sec * 1_000 + ms)
}

fn text_field(bytes: &[u8]) -> String {
    let end = bytes
        .iter()
        .rposition(|&b| b != b' ' && b != 0)
        .map_or(0, |i| i + 1);
    bytes[..end]
        .iter()
        .map(|&b| {
            if (0x20..0x7f).contains(&b) {
                char::from(b)
            } else {
                '?'
            }
        })
        .collect()
}

fn baud(flags: u8) -> Option<u16> {
    match flags & 0x07 {
        1 => Some(100),
        2 => Some(300),
        3 => Some(1200),
        _ => None,
    }
}

/// The channel and spacecraft of a channel word.
fn channel_word(word: u16) -> (u16, u8) {
    (
        word & 0x03ff,
        u8::try_from((word >> 12) & 0x0f).unwrap_or(0),
    )
}

fn decode_dcp(b: &[u8]) -> Option<DcsMessage> {
    // `b` is the whole block; every access is checked.
    let flags = *b.get(6)?;
    let freq = i32::from(le16(b, 28)? & 0x3fff);
    let freq = if freq & 0x2000 != 0 {
        freq - 0x4000
    } else {
        freq
    };
    let noise = le16(b, 30)?;
    let (channel, spacecraft) = channel_word(le16(b, 33)?);
    Some(DcsMessage {
        sequence: u32::from_le_bytes([*b.get(3)?, *b.get(4)?, *b.get(5)?, 0]),
        baud: baud(flags),
        cs2: flags & 0x08 != 0,
        parity_errors: flags & 0x10 != 0,
        no_eot: flags & 0x20 != 0,
        arm: *b.get(7)?,
        address: le32(b, 8)?,
        carrier_start_ms: bcd_time_ms(b.get(12..19)?),
        carrier_end_ms: bcd_time_ms(b.get(19..26)?),
        signal_dbm: f64::from(le16(b, 26)? & 0x03ff) / 10.0,
        freq_offset_hz: f64::from(freq) / 10.0,
        phase_noise_deg: f64::from(noise & 0x0fff) / 100.0,
        good_phase_percent: f64::from(*b.get(32)?) / 2.0,
        modulation: match noise >> 14 {
            1 => Modulation::Normal,
            2 => Modulation::High,
            3 => Modulation::Low,
            _ => Modulation::Unknown,
        },
        channel,
        spacecraft,
        source: text_field(b.get(35..37)?),
        data: b
            .get(BLOCK_PREFIX + DCP_HEADER..b.len() - BLOCK_CRC)?
            .to_vec(),
    })
}

fn decode_missed(b: &[u8]) -> Option<MissedMessage> {
    Some(MissedMessage {
        address: le32(b, 7)?,
        window_start_ms: bcd_time_ms(b.get(11..18)?),
        window_end_ms: bcd_time_ms(b.get(18..25)?),
    })
}

/// Decodes the data field of a type-130 LRIT file.
///
/// # Errors
///
/// [`NotDcs`] when the data is too short or is not of the `DCSH` format; a file with damaged
/// blocks is still returned, with what could be read and the damage counted in
/// [`DcsFile::stats`].
pub fn parse(data: &[u8]) -> Result<DcsFile, NotDcs> {
    if data.len() < FILE_HEADER + FILE_CRC {
        return Err(NotDcs::TooShort);
    }
    if data.get(44..48) != Some(FILE_TYPE.as_slice()) {
        return Err(NotDcs::WrongType);
    }
    let header_crc_ok = le32(data, 60) == Some(crc32(&data[..60]));
    let end = data.len() - FILE_CRC;
    let file_crc_ok = le32(data, end) == Some(crc32(&data[..end]));
    let size_ok = std::str::from_utf8(&data[32..40])
        .ok()
        .and_then(|s| s.trim_matches([' ', '\0']).parse::<usize>().ok())
        == Some(data.len());
    let mut out = DcsFile {
        name: text_field(&data[..32]),
        source: text_field(&data[40..44]),
        header_crc_ok,
        file_crc_ok,
        size_ok,
        messages: Vec::new(),
        missed: Vec::new(),
        stats: ParseStats::default(),
    };
    let mut at = FILE_HEADER;
    while at < end {
        let Some(length) = le16(data, at + 1).map(usize::from) else {
            out.stats.truncated = true;
            break;
        };
        if length < MIN_BLOCK || at + length > end {
            // Nothing after an impossible length can be located.
            out.stats.truncated = true;
            break;
        }
        let block = &data[at..at + length];
        out.stats.blocks += 1;
        let crc_ok = le16(block, length - BLOCK_CRC) == Some(crc16(&block[..length - BLOCK_CRC]));
        match block[0] {
            BLOCK_DCP | BLOCK_MISSED => {
                let header = if block[0] == BLOCK_DCP {
                    DCP_HEADER
                } else {
                    MISSED_HEADER
                };
                if length < BLOCK_PREFIX + header + BLOCK_CRC {
                    out.stats.malformed_blocks += 1;
                } else if !crc_ok {
                    out.stats.crc_errors += 1;
                } else if block[0] == BLOCK_DCP {
                    match decode_dcp(block) {
                        Some(m) => out.messages.push(m),
                        None => out.stats.malformed_blocks += 1,
                    }
                } else {
                    match decode_missed(block) {
                        Some(m) => out.missed.push(m),
                        None => out.stats.malformed_blocks += 1,
                    }
                }
            }
            _ => out.stats.unknown_blocks += 1,
        }
        at += length;
    }
    Ok(out)
}

/// Builders of synthetic DCS files, for the tests of this crate and of the application.
#[cfg(any(test, feature = "test-support"))]
pub mod testing {
    use super::{
        BLOCK_CRC, BLOCK_DCP, BLOCK_MISSED, DCP_HEADER, FILE_HEADER, MISSED_HEADER, crc16, crc32,
    };

    /// The fields of a synthetic DCP message.
    #[derive(Clone, Debug)]
    pub struct Spec {
        /// Platform address.
        pub address: u32,
        /// Data rate flag bits (1 = 100, 2 = 300, 3 = 1200 baud).
        pub flags: u8,
        /// Abnormal-message flags.
        pub arm: u8,
        /// Carrier start, `(year since 2000, day of year, hour, minute, second, millisecond)`.
        pub start: (u8, u16, u8, u8, u8, u16),
        /// Message end, same form.
        pub end: (u8, u16, u8, u8, u8, u16),
        /// Raw signal word (10 bits, tenths of dBm).
        pub signal: u16,
        /// Raw 14-bit frequency offset word (tenths of Hz, two's complement).
        pub freq: u16,
        /// Raw phase noise word: low 12 bits in hundredths of a degree, top two the index.
        pub noise: u16,
        /// Good phase, in half percent.
        pub good_phase: u8,
        /// Raw channel word.
        pub channel_word: u16,
        /// Source code.
        pub source: [u8; 2],
        /// Data as received (type code first).
        pub data: Vec<u8>,
    }

    impl Spec {
        /// A message of platform `address` carrying `text` after a type code, with ordinary
        /// values: 1200 baud, 45.6 dBm, +1.2 Hz, 0.5 degrees, normal index, channel 123 of
        /// GOES-East, received at 2026-11-18 16:28:15.
        #[must_use]
        pub fn new(address: u32, text: &str) -> Self {
            let mut data = vec![0x41];
            data.extend(text.bytes().map(with_parity));
            Self {
                address,
                flags: 0x03,
                arm: 0,
                start: (26, 322, 16, 28, 15, 120),
                end: (26, 322, 16, 28, 17, 40),
                signal: 456,
                freq: 12,
                noise: 0x0032 | 0x4000,
                good_phase: 198,
                channel_word: 0x007b | 0x1000,
                source: *b"UP",
                data,
            }
        }
    }

    /// `byte` with an even parity bit in bit 7.
    #[must_use]
    pub fn with_parity(byte: u8) -> u8 {
        if byte.count_ones() % 2 == 1 {
            byte | 0x80
        } else {
            byte
        }
    }

    /// The seven BCD octets of a time.
    #[must_use]
    pub fn bcd(t: (u8, u16, u8, u8, u8, u16)) -> [u8; 7] {
        let (year, doy, hour, minute, second, ms) = t;
        let digits = [
            ms % 10,
            (ms / 10) % 10,
            ms / 100,
            u16::from(second % 10),
            u16::from(second / 10),
            u16::from(minute % 10),
            u16::from(minute / 10),
            u16::from(hour % 10),
            u16::from(hour / 10),
            doy % 10,
            (doy / 10) % 10,
            doy / 100,
            u16::from(year % 10),
            u16::from(year / 10),
        ];
        let mut out = [0_u8; 7];
        for (i, byte) in out.iter_mut().enumerate() {
            *byte = u8::try_from(digits[2 * i] | (digits[2 * i + 1] << 4)).unwrap_or(0);
        }
        out
    }

    fn finish(mut block: Vec<u8>) -> Vec<u8> {
        let length = u16::try_from(block.len() + BLOCK_CRC).unwrap_or(u16::MAX);
        block[1..3].copy_from_slice(&length.to_le_bytes());
        let crc = crc16(&block);
        block.extend_from_slice(&crc.to_le_bytes());
        block
    }

    /// A DCP message block with a correct CRC.
    ///
    /// # Panics
    ///
    /// When the header layout above is changed without this builder.
    #[must_use]
    pub fn dcp_block(sequence: u32, m: &Spec) -> Vec<u8> {
        let mut b = vec![BLOCK_DCP, 0, 0];
        b.extend_from_slice(&sequence.to_le_bytes()[..3]);
        b.push(m.flags);
        b.push(m.arm);
        b.extend_from_slice(&m.address.to_le_bytes());
        b.extend_from_slice(&bcd(m.start));
        b.extend_from_slice(&bcd(m.end));
        b.extend_from_slice(&m.signal.to_le_bytes());
        b.extend_from_slice(&m.freq.to_le_bytes());
        b.extend_from_slice(&m.noise.to_le_bytes());
        b.push(m.good_phase);
        b.extend_from_slice(&m.channel_word.to_le_bytes());
        b.extend_from_slice(&m.source);
        // Two octets the layout leaves between the source code and the data.
        b.extend_from_slice(&[0, 0]);
        assert_eq!(b.len(), 3 + DCP_HEADER);
        b.extend_from_slice(&m.data);
        finish(b)
    }

    /// A missed-message block with a correct CRC.
    ///
    /// # Panics
    ///
    /// When the header layout above is changed without this builder.
    #[must_use]
    pub fn missed_block(sequence: u32, address: u32, m: &Spec) -> Vec<u8> {
        let mut b = vec![BLOCK_MISSED, 0, 0];
        b.extend_from_slice(&sequence.to_le_bytes()[..3]);
        b.push(m.flags);
        b.extend_from_slice(&address.to_le_bytes());
        b.extend_from_slice(&bcd(m.start));
        b.extend_from_slice(&bcd(m.end));
        b.extend_from_slice(&m.channel_word.to_le_bytes());
        assert_eq!(b.len(), 3 + MISSED_HEADER);
        finish(b)
    }

    /// A block of an unknown identifier with a correct CRC.
    #[must_use]
    pub fn other_block(id: u8, body: &[u8]) -> Vec<u8> {
        let mut b = vec![id, 0, 0];
        b.extend_from_slice(body);
        finish(b)
    }

    /// A file of the given blocks, with correct header and file CRCs.
    #[must_use]
    pub fn file(name: &str, blocks: &[Vec<u8>]) -> Vec<u8> {
        let body: usize = blocks.iter().map(Vec::len).sum();
        let total = FILE_HEADER + body + 4;
        let mut f = vec![b' '; 60];
        f[..name.len()].copy_from_slice(name.as_bytes());
        f[32..40].fill(b' ');
        let size = total.to_string();
        f[32..32 + size.len()].copy_from_slice(size.as_bytes());
        f[40..44].copy_from_slice(b"NCCF");
        f[44..48].copy_from_slice(b"DCSH");
        let crc = crc32(&f);
        f.extend_from_slice(&crc.to_le_bytes());
        for b in blocks {
            f.extend_from_slice(b);
        }
        let crc = crc32(&f);
        f.extend_from_slice(&crc.to_le_bytes());
        f
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{Spec, dcp_block, file, missed_block, other_block, with_parity};
    use super::*;

    fn ms(year: i64, doy: i64, h: i64, m: i64, s: i64, milli: i64) -> i64 {
        (((days_to_january_first(year) + doy - 1) * 24 + h) * 60 + m) * 60_000 + s * 1_000 + milli
    }

    #[test]
    fn crcs_match_their_published_check_values() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc16(b"123456789"), 0x29B1);
    }

    #[test]
    fn a_time_is_read_from_its_bcd_digits() {
        // 1970-01-01 is day 1 of year 70 in no valid stamp; use known dates.
        assert_eq!(days_to_january_first(1970), 0);
        assert_eq!(days_to_january_first(2000), 10_957);
        assert_eq!(days_to_january_first(2026), 20_454);
        let t = super::testing::bcd((26, 322, 16, 28, 15, 120));
        assert_eq!(bcd_time_ms(&t), Some(ms(2026, 322, 16, 28, 15, 120)));
        // 2026 day 322 is 2026-11-18.
        assert_eq!(
            bcd_time_ms(&t),
            Some((20_454 + 321) * 86_400_000 + (16 * 3600 + 28 * 60 + 15) * 1000 + 120)
        );
        assert_eq!(bcd_time_ms(&t[..6]), None);
    }

    #[test]
    fn the_fields_of_a_time_are_checked() {
        for bad in [
            (26, 0, 1, 1, 1, 1),
            (26, 366, 1, 1, 1, 1),
            (26, 100, 24, 0, 0, 0),
            (26, 100, 1, 60, 0, 0),
            (26, 100, 1, 1, 61, 0),
        ] {
            assert_eq!(bcd_time_ms(&super::testing::bcd(bad)), None, "{bad:?}");
        }
        // A leap year has a day 366.
        assert!(bcd_time_ms(&super::testing::bcd((24, 366, 0, 0, 0, 0))).is_some());
        // A digit above 9.
        let mut t = super::testing::bcd((26, 100, 1, 1, 1, 1));
        t[0] = 0xFA;
        assert_eq!(bcd_time_ms(&t), None);
    }

    #[test]
    fn one_message_is_decoded_with_every_field() {
        let spec = Spec::new(0xCE12_AB34, "temp 21.4\r\nhum 40");
        let f = parse(&file("pH-test", &[dcp_block(7, &spec)])).unwrap();
        assert!(f.header_crc_ok && f.file_crc_ok && f.size_ok);
        assert_eq!(f.name, "pH-test");
        assert_eq!(f.source, "NCCF");
        assert_eq!(f.messages.len(), 1);
        assert_eq!(f.stats.blocks, 1);
        let m = &f.messages[0];
        assert_eq!(m.sequence, 7);
        assert_eq!(m.address_hex(), "CE12AB34");
        assert_eq!(m.baud, Some(1200));
        assert!(!m.cs2 && !m.parity_errors && !m.no_eot);
        assert_eq!(m.carrier_start_ms, Some(ms(2026, 322, 16, 28, 15, 120)));
        assert_eq!(m.carrier_end_ms, Some(ms(2026, 322, 16, 28, 17, 40)));
        assert!((m.signal_dbm - 45.6).abs() < 1e-9);
        assert!((m.freq_offset_hz - 1.2).abs() < 1e-9);
        assert!((m.phase_noise_deg - 0.5).abs() < 1e-9);
        assert!((m.good_phase_percent - 99.0).abs() < 1e-9);
        assert_eq!(m.modulation, Modulation::Normal);
        assert_eq!((m.channel, m.spacecraft), (123, 1));
        assert_eq!(m.spacecraft_name(), "GOES-East");
        assert_eq!(m.source, "UP");
        assert_eq!(m.type_code(), Some(1));
        assert_eq!(m.text(), "temp 21.4\r\nhum 40");
        assert_eq!(m.data.len(), 1 + "temp 21.4\r\nhum 40".len());
        // Parity is kept in the bytes and removed in the text.
        assert!(m.data.iter().any(|b| b & 0x80 != 0));
    }

    #[test]
    fn many_messages_keep_their_order() {
        let blocks: Vec<_> = (0..50_u32)
            .map(|i| dcp_block(i, &Spec::new(0x1000_0000 + i, &format!("n={i}"))))
            .collect();
        let f = parse(&file("many", &blocks)).unwrap();
        assert_eq!(f.messages.len(), 50);
        assert_eq!(f.stats.blocks, 50);
        for (i, m) in f.messages.iter().enumerate() {
            assert_eq!(m.address, 0x1000_0000 + u32::try_from(i).unwrap());
            assert_eq!(m.text(), format!("n={i}"));
        }
    }

    #[test]
    fn a_missed_message_block_is_parsed_and_never_required() {
        let spec = Spec::new(1, "");
        let f = parse(&file(
            "missed",
            &[
                dcp_block(1, &Spec::new(0xAA, "a")),
                missed_block(2, 0xBB, &spec),
            ],
        ))
        .unwrap();
        assert_eq!(f.messages.len(), 1);
        assert_eq!(
            f.missed,
            [MissedMessage {
                address: 0xBB,
                window_start_ms: Some(ms(2026, 322, 16, 28, 15, 120)),
                window_end_ms: Some(ms(2026, 322, 16, 28, 17, 40)),
            }]
        );
        // A file with no messages and no missed blocks is a valid, empty file.
        let empty = parse(&file("empty", &[])).unwrap();
        assert!(empty.messages.is_empty() && empty.missed.is_empty());
    }

    #[test]
    fn flags_and_words_at_their_limits() {
        let mut s = Spec::new(0xFFFF_FFFF, "x");
        s.flags = 0x07 | 0x08 | 0x10 | 0x20; // undefined baud, cs2, parity, no EOT
        s.arm = 0x7f;
        s.signal = 0x03ff;
        s.freq = 0x2000; // most negative: -819.2 Hz
        s.noise = 0x0fff | (3 << 14);
        s.good_phase = 255;
        s.channel_word = 0x03ff | (4 << 12);
        s.source = *b"d1";
        let f = parse(&file("limits", &[dcp_block(0x00FF_FFFF, &s)])).unwrap();
        let m = &f.messages[0];
        assert_eq!(m.sequence, 0x00FF_FFFF);
        assert_eq!(m.address, u32::MAX);
        assert_eq!(m.baud, None);
        assert!(m.cs2 && m.parity_errors && m.no_eot);
        assert_eq!(arm_flags(m.arm).len(), 7);
        assert!((m.signal_dbm - 102.3).abs() < 1e-9);
        assert!((m.freq_offset_hz + 819.2).abs() < 1e-9);
        assert!((m.phase_noise_deg - 40.95).abs() < 1e-9);
        assert_eq!(m.modulation, Modulation::Low);
        assert!((m.good_phase_percent - 127.5).abs() < 1e-9);
        assert_eq!((m.channel, m.spacecraft), (1023, 4));
        assert_eq!(m.spacecraft_name(), "GOES-Test");
        assert_eq!(m.source, "d1");
        // The other end: zeros.
        let mut z = Spec::new(0, "");
        z.flags = 0;
        z.signal = 0;
        z.freq = 0x1fff; // most positive: +819.1 Hz
        z.noise = 0;
        z.channel_word = 0;
        z.data = Vec::new();
        let f = parse(&file("zero", &[dcp_block(0, &z)])).unwrap();
        let m = &f.messages[0];
        assert_eq!(m.modulation, Modulation::Unknown);
        assert!((m.freq_offset_hz - 819.1).abs() < 1e-9);
        assert_eq!((m.baud, m.spacecraft_name()), (None, ""));
        assert_eq!(m.type_code(), None);
        assert_eq!(m.text(), "");
        assert_eq!(arm_flags(0), Vec::<&str>::new());
    }

    #[test]
    fn the_text_removes_parity_and_neutralizes_controls() {
        let mut s = Spec::new(1, "");
        s.data = vec![
            0x01,
            with_parity(b'A'),
            with_parity(0x07),
            with_parity(b'\n'),
            0xFF,
            0x7f,
        ];
        let f = parse(&file("t", &[dcp_block(1, &s)])).unwrap();
        assert_eq!(f.messages[0].text(), "A?\n??");
        assert_eq!(f.messages[0].data, s.data);
    }

    #[test]
    fn a_wrong_block_crc_is_counted_and_the_rest_is_read() {
        let mut bad = dcp_block(2, &Spec::new(2, "bad"));
        let n = bad.len();
        bad[n - 1] ^= 0xff;
        let f = parse(&file(
            "crc",
            &[
                dcp_block(1, &Spec::new(1, "one")),
                bad,
                dcp_block(3, &Spec::new(3, "three")),
            ],
        ))
        .unwrap();
        assert_eq!(f.stats.crc_errors, 1);
        assert_eq!(f.stats.blocks, 3);
        assert_eq!(
            f.messages.iter().map(DcsMessage::text).collect::<Vec<_>>(),
            ["one", "three"]
        );
    }

    #[test]
    fn a_flipped_octet_inside_a_block_is_caught_by_its_crc() {
        let mut one = dcp_block(1, &Spec::new(1, "payload"));
        one[20] ^= 0x01;
        let f = parse(&file("flip", &[one])).unwrap();
        assert_eq!((f.messages.len(), f.stats.crc_errors), (0, 1));
        // The file CRC was computed over the damaged block, so it matches; damage made after the
        // file was written breaks it, and only it.
        assert!(f.file_crc_ok);
        let mut data = file("flip", &[dcp_block(1, &Spec::new(1, "payload"))]);
        data[80] ^= 0x01;
        let f = parse(&data).unwrap();
        assert!(!f.file_crc_ok);
        assert!(f.header_crc_ok);
    }

    #[test]
    fn an_unknown_block_is_counted_and_skipped() {
        let f = parse(&file(
            "unknown",
            &[
                dcp_block(1, &Spec::new(1, "a")),
                other_block(9, b"future block"),
                dcp_block(2, &Spec::new(2, "b")),
            ],
        ))
        .unwrap();
        assert_eq!(f.stats.unknown_blocks, 1);
        assert_eq!(f.messages.len(), 2);
    }

    #[test]
    fn a_block_too_short_for_its_header_is_counted() {
        let f = parse(&file(
            "short",
            &[
                other_block(BLOCK_DCP, b"tiny"),
                other_block(BLOCK_MISSED, b"tiny"),
                dcp_block(2, &Spec::new(2, "b")),
            ],
        ))
        .unwrap();
        assert_eq!(f.stats.malformed_blocks, 2);
        assert_eq!(f.messages.len(), 1);
    }

    #[test]
    fn a_bad_length_ends_the_file_and_keeps_what_came_before() {
        let mut broken = dcp_block(2, &Spec::new(2, "b"));
        broken[1] = 0xff;
        broken[2] = 0xff;
        let f = parse(&file(
            "length",
            &[
                dcp_block(1, &Spec::new(1, "a")),
                broken,
                dcp_block(3, &Spec::new(3, "c")),
            ],
        ))
        .unwrap();
        assert!(f.stats.truncated);
        assert_eq!(f.messages.len(), 1);
        // A length below the minimum.
        let mut tiny = dcp_block(2, &Spec::new(2, "b"));
        tiny[1] = 2;
        tiny[2] = 0;
        let f = parse(&file("length", &[tiny])).unwrap();
        assert!(f.stats.truncated);
    }

    #[test]
    fn a_truncated_file_loses_only_its_cut_tail() {
        let blocks: Vec<_> = (0..4_u32)
            .map(|i| dcp_block(i, &Spec::new(i + 1, "text")))
            .collect();
        let whole = file("cut", &blocks);
        // Cut inside the last block and keep a stub in place of the file CRC.
        let cut = &whole[..whole.len() - 20];
        let f = parse(cut).unwrap();
        assert!(f.stats.truncated);
        assert!(!f.file_crc_ok && !f.size_ok);
        assert_eq!(f.messages.len(), 3);
    }

    #[test]
    fn the_old_format_and_short_data_are_not_parsed() {
        assert_eq!(parse(&[]), Err(NotDcs::TooShort));
        assert_eq!(parse(&[0; 67]), Err(NotDcs::TooShort));
        assert_eq!(parse(&[0; 200]), Err(NotDcs::WrongType));
        let mut old = file("old", &[dcp_block(1, &Spec::new(1, "a"))]);
        old[44..48].copy_from_slice(b"DCSX");
        assert_eq!(parse(&old), Err(NotDcs::WrongType));
    }

    #[test]
    fn random_and_damaged_input_never_panics() {
        // A small xorshift generator: the test needs no external dependency and is repeatable.
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for round in 0..2_000 {
            let len = usize::try_from(next() % 400).unwrap();
            let mut data: Vec<u8> = (0..len).map(|_| next().to_le_bytes()[0]).collect();
            if round % 2 == 0 && data.len() >= 48 {
                data[44..48].copy_from_slice(b"DCSH");
            }
            let _ = parse(&data);
        }
        let valid = file(
            "fuzz",
            &[
                dcp_block(1, &Spec::new(1, "alpha")),
                missed_block(2, 9, &Spec::new(1, "")),
                dcp_block(3, &Spec::new(3, "omega")),
            ],
        );
        for cut in 0..valid.len() {
            let _ = parse(&valid[..cut]);
        }
        for _ in 0..3_000 {
            let mut data = valid.clone();
            for _ in 0..=(next() % 4) {
                let i = usize::try_from(next()).unwrap() % data.len();
                data[i] = next().to_le_bytes()[0];
            }
            let _ = parse(&data);
        }
    }
}
