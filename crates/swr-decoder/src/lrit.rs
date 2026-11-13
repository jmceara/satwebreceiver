// SPDX-License-Identifier: GPL-3.0-or-later

//! LRIT/HRIT file headers (task 083): the header records of the CGMS LRIT/HRIT global
//! specification shared by every mission — record framing, the primary header (type 0) and the
//! global records 1–7. Mission-specific records (128–255) are kept as raw records for the
//! protocol plugin, and unknown types are preserved and skipped by their length, never an error.
//!
//! Integers are most-significant octet first, signed ones two's complement. Every offset and
//! length from the file is checked against the file and the declared header length; parsing
//! borrows the file (no copy, no allocation) and never panics.

/// Octets of the primary header record.
pub const PRIMARY_HEADER_OCTETS: usize = 16;
/// Octets before a record's payload: type (1) and record length (2).
pub const RECORD_PREFIX_OCTETS: usize = 3;

/// Why a file's headers are refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LritError {
    /// Shorter than the primary header.
    TooShort,
    /// The first record is not a primary header of the documented length.
    NoPrimaryHeader,
    /// The total header length is shorter than the primary header or beyond the file.
    HeaderLength,
    /// A record is shorter than its prefix or crosses the end of the headers.
    RecordLength {
        /// Offset of the record.
        offset: usize,
    },
}

impl std::fmt::Display for LritError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooShort => f.write_str("shorter than the primary header"),
            Self::NoPrimaryHeader => f.write_str("the first record is not a primary header"),
            Self::HeaderLength => f.write_str("the total header length is out of the file"),
            Self::RecordLength { offset } => {
                write!(f, "the record at offset {offset} has an impossible length")
            }
        }
    }
}

impl std::error::Error for LritError {}

/// The primary header (type 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrimaryHeader {
    /// File type code.
    pub file_type: u8,
    /// Octets of every header record; the data field starts here.
    pub total_header_length: u32,
    /// Length of the data field, bits.
    pub data_field_bits: u64,
}

/// One header record as transmitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeaderRecord<'a> {
    /// Record type.
    pub header_type: u8,
    /// Offset in the file.
    pub offset: usize,
    /// The whole record (prefix included).
    pub bytes: &'a [u8],
}

impl<'a> HeaderRecord<'a> {
    /// The payload after the type and length.
    #[must_use]
    pub fn payload(&self) -> &'a [u8] {
        self.bytes.get(RECORD_PREFIX_OCTETS..).unwrap_or(&[])
    }
}

/// The parsed headers of a file: the primary header and every record, borrowed from the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LritHeaders<'a> {
    /// The primary header.
    pub primary: PrimaryHeader,
    headers: &'a [u8],
}

impl<'a> LritHeaders<'a> {
    /// Parses and checks the headers of `file`: the primary header first, every record inside the
    /// declared header length, the records ending exactly there.
    ///
    /// # Errors
    ///
    /// The first problem found ([`LritError`]).
    pub fn parse(file: &'a [u8]) -> Result<Self, LritError> {
        if file.len() < PRIMARY_HEADER_OCTETS {
            return Err(LritError::TooShort);
        }
        if file[0] != 0 || u16::from_be_bytes([file[1], file[2]]) != 16 {
            return Err(LritError::NoPrimaryHeader);
        }
        let total = u32::from_be_bytes([file[4], file[5], file[6], file[7]]);
        let mut bits = [0u8; 8];
        bits.copy_from_slice(&file[8..16]);
        let primary = PrimaryHeader {
            file_type: file[3],
            total_header_length: total,
            data_field_bits: u64::from_be_bytes(bits),
        };
        let end = usize::try_from(total).map_err(|_| LritError::HeaderLength)?;
        if end < PRIMARY_HEADER_OCTETS || end > file.len() {
            return Err(LritError::HeaderLength);
        }
        let headers = Self {
            primary,
            headers: &file[..end],
        };
        for record in headers.records() {
            record?;
        }
        Ok(headers)
    }

    /// The header records in order (the primary header first).
    #[must_use]
    pub fn records(&self) -> Records<'a> {
        Records {
            headers: self.headers,
            offset: 0,
            failed: false,
        }
    }

    /// The first record of `header_type`.
    #[must_use]
    pub fn find(&self, header_type: u8) -> Option<HeaderRecord<'a>> {
        self.records()
            .filter_map(Result::ok)
            .find(|r| r.header_type == header_type)
    }

    /// Octets of the headers.
    #[must_use]
    pub fn len(&self) -> usize {
        self.headers.len()
    }

    /// Never true for parsed headers (the primary header is there).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.headers.is_empty()
    }

    /// The image structure record (type 1), when present and long enough.
    #[must_use]
    pub fn image_structure(&self) -> Option<ImageStructure> {
        let p = self.find(1)?.payload();
        Some(ImageStructure {
            bits_per_pixel: *p.first()?,
            columns: u16::from_be_bytes([*p.get(1)?, *p.get(2)?]),
            lines: u16::from_be_bytes([*p.get(3)?, *p.get(4)?]),
            compression: *p.get(5)?,
        })
    }

    /// The image navigation record (type 2), when present and long enough.
    #[must_use]
    pub fn image_navigation(&self) -> Option<ImageNavigation<'a>> {
        let p = self.find(2)?.payload();
        let int = |at: usize| -> Option<i32> {
            Some(i32::from_be_bytes(p.get(at..at + 4)?.try_into().ok()?))
        };
        Some(ImageNavigation {
            projection: text(p.get(..32)?),
            column_scaling: int(32)?,
            line_scaling: int(36)?,
            column_offset: int(40)?,
            line_offset: int(44)?,
        })
    }

    /// The annotation text (type 4), when present.
    #[must_use]
    pub fn annotation(&self) -> Option<&'a str> {
        Some(text(self.find(4)?.payload()))
    }

    /// The time stamp (type 5), when present and long enough.
    #[must_use]
    pub fn time_stamp(&self) -> Option<TimeStamp> {
        let p = self.find(5)?.payload();
        Some(TimeStamp {
            preamble: *p.first()?,
            days: u16::from_be_bytes([*p.get(1)?, *p.get(2)?]),
            milliseconds: u32::from_be_bytes(p.get(3..7)?.try_into().ok()?),
        })
    }

    /// The ancillary text (type 6), when present.
    #[must_use]
    pub fn ancillary_text(&self) -> Option<&'a str> {
        Some(text(self.find(6)?.payload()))
    }
}

/// The records of a file's headers; stops after the first malformed one.
#[derive(Clone, Debug)]
pub struct Records<'a> {
    headers: &'a [u8],
    offset: usize,
    failed: bool,
}

impl<'a> Iterator for Records<'a> {
    type Item = Result<HeaderRecord<'a>, LritError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed || self.offset >= self.headers.len() {
            return None;
        }
        let at = self.offset;
        let rest = &self.headers[at..];
        let length = match rest {
            [_, a, b, ..] => usize::from(u16::from_be_bytes([*a, *b])),
            _ => 0,
        };
        if length < RECORD_PREFIX_OCTETS || length > rest.len() {
            self.failed = true;
            return Some(Err(LritError::RecordLength { offset: at }));
        }
        self.offset += length;
        Some(Ok(HeaderRecord {
            header_type: rest[0],
            offset: at,
            bytes: &rest[..length],
        }))
    }
}

/// The image structure record (type 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageStructure {
    /// Bits per pixel.
    pub bits_per_pixel: u8,
    /// Columns.
    pub columns: u16,
    /// Lines.
    pub lines: u16,
    /// Compression flag (0 none).
    pub compression: u8,
}

/// The image navigation record (type 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageNavigation<'a> {
    /// Projection name.
    pub projection: &'a str,
    /// Column scaling factor (signed).
    pub column_scaling: i32,
    /// Line scaling factor (signed).
    pub line_scaling: i32,
    /// Column offset (signed).
    pub column_offset: i32,
    /// Line offset (signed).
    pub line_offset: i32,
}

/// The time stamp record (type 5): a CCSDS day-segmented time after a preamble octet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeStamp {
    /// The leading octet.
    pub preamble: u8,
    /// Days since 1958-01-01.
    pub days: u16,
    /// Milliseconds of the day.
    pub milliseconds: u32,
}

/// A character field as text: the ASCII prefix up to the first NUL or non-ASCII octet, trailing
/// spaces removed (the field is untrusted; nothing else is interpreted).
#[must_use]
pub fn text(bytes: &[u8]) -> &str {
    let end = bytes
        .iter()
        .position(|&b| b == 0 || !b.is_ascii())
        .unwrap_or(bytes.len());
    std::str::from_utf8(&bytes[..end])
        .unwrap_or_default()
        .trim_end()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_and_global_types() {
        let mut file = vec![0, 0, 16, 2, 0, 0, 0, 35, 0, 0, 0, 0, 0, 0, 0, 16];
        file.extend_from_slice(&[4, 0, 9, b'n', b'a', b'm', b'e', b' ', 0]);
        file.extend_from_slice(&[200, 0, 10, 1, 2, 3, 4, 5, 6, 7]);
        file.extend_from_slice(b"AB");
        let h = LritHeaders::parse(&file).unwrap();
        assert_eq!(h.primary.file_type, 2);
        assert_eq!(h.primary.data_field_bits, 16);
        assert_eq!(h.annotation(), Some("name"));
        assert_eq!(h.records().count(), 3);
        assert_eq!(h.find(200).unwrap().payload(), &[1, 2, 3, 4, 5, 6, 7]);
        assert!(h.image_structure().is_none());
        let mut bad = file.clone();
        bad[18] = 200;
        assert!(LritHeaders::parse(&bad).is_err());
        assert_eq!(LritHeaders::parse(&file[..10]), Err(LritError::TooShort));
    }
}
