// SPDX-License-Identifier: GPL-3.0-or-later

//! EMWIN processing (task 084): the product handler of the EMWIN kind. It receives the
//! reconstructed EMWIN files from the file reconstruction stage and delivers the product(s) each one
//! contains, with their product record ([`crate::product`]): the data field itself when the file is
//! not compressed, or the members of its ZIP archive, expanded within [`EmwinLimits`].
//!
//! A pure transformation: no disk or network I/O. Every identifier and layout comes from
//! `docs/protocols/emwin.md` (row id in brackets; `tests/protocol_rows.rs` checks that each cited
//! row exists). Content from the air is hostile: names from the stream are metadata only (the
//! product name is built from the sanitized annotation and a validated extension), sizes are checked
//! before anything is expanded, nested archives are not expanded, and no input panics. Nothing is
//! dropped silently: a product that cannot be extracted leaves as the container's original bytes,
//! marked `not-extracted` with the reason, and every case is counted ([`EmwinStatus`]).

use std::sync::{Arc, RwLock};

use swr_decoder::lrit::LritHeaders;
use swr_plugin::Output;

use crate::file_reconstruction::HandlerBuilder;
use crate::lrit::{ProductHandler, ProductKind, ReconstructedFile, noaa_header};
use crate::product::{Product, ProductRecord, ProductStatus, push_product, source_record, stem};
use crate::report::Published;
use crate::selection::{Selection, StoredKind};

/// [EMWIN-ID-06] `noaa_specific_compression` of an uncompressed EMWIN file. Implementation only.
pub const COMPRESSION_NONE: u8 = 0;
/// [EMWIN-ID-06] `noaa_specific_compression` of an EMWIN file whose data field is a ZIP archive.
/// Implementation only.
pub const COMPRESSION_ZIP: u8 = 10;
/// [EMWIN-ID-04] `file_type_code` of EMWIN files (alphanumeric text). Implementation only.
pub const FILE_TYPE_EMWIN: u8 = 2;
/// [EMWIN-NAME-03] originator of every EMWIN file name. Confirmed (E1).
pub const ORIGINATOR: &str = "KWIN";
/// [EMWIN-NAME-07] extension of text products. Confirmed (E1).
pub const EXTENSION_TEXT: &str = "TXT";
/// [EMWIN-NAME-07] [EMWIN-KIND-02] extensions of graphic products (JPEG also spelled out).
/// Confirmed (E1, E2).
pub const EXTENSIONS_GRAPHIC: [&str; 4] = ["GIF", "PNG", "JPG", "JPEG"];
/// [EMWIN-NAME-07] [EMWIN-OPEN-03] extensions of archives (never expanded when nested).
pub const EXTENSIONS_ARCHIVE: [&str; 2] = ["ZIS", "ZIP"];
/// [EMWIN-KIND-04] signatures of the graphic formats, with the extension each one gets.
pub const GRAPHIC_SIGNATURES: [(&[u8], &str); 4] = [
    (b"GIF87a", "GIF"),
    (b"GIF89a", "GIF"),
    (&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A], "PNG"),
    (&[0xFF, 0xD8, 0xFF], "JPG"),
];
/// [EMWIN-ZIP-01] signature of the end of central directory record.
pub const EOCD_SIGNATURE: u32 = 0x0605_4b50;
/// [EMWIN-ZIP-01] length of the end of central directory record without its comment.
pub const EOCD_OCTETS: usize = 22;
/// [EMWIN-ZIP-02] signature of a central directory file header.
pub const CENTRAL_SIGNATURE: u32 = 0x0201_4b50;
/// [EMWIN-ZIP-02] length of a central directory file header without its variable fields.
pub const CENTRAL_OCTETS: usize = 46;
/// [EMWIN-ZIP-03] signature of a local file header.
pub const LOCAL_SIGNATURE: u32 = 0x0403_4b50;
/// [EMWIN-ZIP-03] length of a local file header without its variable fields.
pub const LOCAL_OCTETS: usize = 30;
/// [EMWIN-ZIP-04] compression method "stored".
pub const METHOD_STORED: u16 = 0;
/// [EMWIN-ZIP-04] compression method "deflated" (raw DEFLATE, RFC 1951).
pub const METHOD_DEFLATED: u16 = 8;
/// [EMWIN-ZIP-05] general purpose flag bit 0: the entry is encrypted.
pub const FLAG_ENCRYPTED: u16 = 0x0001;
/// [EMWIN-ZIP-06] CRC-32 polynomial (reflected).
pub const CRC32_POLYNOMIAL: u32 = 0xEDB8_8320;
// The shared CRC-32 of `swr-plugin` is the one this row names.
const _: () = assert!(CRC32_POLYNOMIAL == swr_plugin::png::CRC32_POLYNOMIAL);

/// Product type prefix of the units of this handler (`emwin-<kind>`).
pub const PRODUCT_PREFIX: &str = "emwin";

/// The kinds of EMWIN product.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EmwinKind {
    /// A text product (WMO bulletin), [EMWIN-KIND-01].
    Text,
    /// A graphic product (GIF, PNG, JPEG), [EMWIN-KIND-02].
    Graphic,
    /// Anything else, delivered raw: unknown extension or content, nested archive, or a container
    /// that could not be expanded.
    Unknown,
}

impl EmwinKind {
    /// Every kind, in order.
    pub const ALL: [Self; 3] = [Self::Text, Self::Graphic, Self::Unknown];

    /// Stable name (the unit type is `emwin-<name>`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Graphic => "graphic",
            Self::Unknown => "unknown",
        }
    }

    /// Index in [`Self::ALL`].
    #[must_use]
    pub fn index(self) -> usize {
        self as usize
    }
}

/// Expansion limits of the archives (documented in `docs/modules/swr-plugin-goes-hrit.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EmwinLimits {
    /// Most entries in one archive; an archive with more is not expanded.
    pub max_entries: usize,
    /// Largest expanded entry, in octets; a larger entry is not expanded.
    pub max_entry_octets: usize,
    /// Largest total expanded size of one archive; the entries past it are not expanded.
    pub max_total_octets: usize,
}

impl Default for EmwinLimits {
    /// 8 entries, 4 MiB per entry, 8 MiB per archive (the observed archives have one entry under
    /// 50 kB).
    fn default() -> Self {
        Self {
            max_entries: 8,
            max_entry_octets: 4 << 20,
            max_total_octets: 8 << 20,
        }
    }
}

// ---- Names. ----

/// A date and time from a name, read as UTC ([EMWIN-NAME-05]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NameTime {
    /// Year.
    pub year: u16,
    /// Month, 1–12.
    pub month: u8,
    /// Day, 1–31.
    pub day: u8,
    /// Hour, 0–23.
    pub hour: u8,
    /// Minute, 0–59.
    pub minute: u8,
    /// Second, 0–60.
    pub second: u8,
}

impl NameTime {
    /// RFC 3339 text with the `Z` suffix.
    #[must_use]
    pub fn rfc3339(&self) -> String {
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }

    fn parse(text: &str) -> Option<Self> {
        if text.len() != 14 || !text.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let n = |r: std::ops::Range<usize>| text[r].parse::<u16>().ok();
        let t = Self {
            year: n(0..4)?,
            month: u8::try_from(n(4..6)?).ok()?,
            day: u8::try_from(n(6..8)?).ok()?,
            hour: u8::try_from(n(8..10)?).ok()?,
            minute: u8::try_from(n(10..12)?).ok()?,
            second: u8::try_from(n(12..14)?).ok()?,
        };
        let valid = (1..=12).contains(&t.month)
            && (1..=31).contains(&t.day)
            && t.hour < 24
            && t.minute < 60
            && t.second <= 60;
        valid.then_some(t)
    }
}

/// The WMO abbreviated heading of an `A` name ([EMWIN-NAME-02]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WmoHeading {
    /// `T1T2A1A2ii`.
    pub ttaaii: String,
    /// `CCCC`.
    pub cccc: String,
    /// `YYGGgg`.
    pub yygggg: String,
    /// `BBB`, when present.
    pub bbb: Option<String>,
}

/// The fields of an EMWIN file name ([EMWIN-NAME-01]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmwinName {
    /// `A` (WMO heading) or `Z` (local identifier).
    pub pflag: char,
    /// The product identifier field as written.
    pub identifier: String,
    /// The WMO heading, for an `A` name whose identifier parses.
    pub heading: Option<WmoHeading>,
    /// The originator (`KWIN`).
    pub originator: String,
    /// Creation time of the file ([EMWIN-NAME-04]).
    pub created: NameTime,
    /// Message sequence number ([EMWIN-NAME-06]).
    pub sequence: Option<u32>,
    /// EMWIN priority, 1–4 ([EMWIN-NAME-06]).
    pub priority: Option<u8>,
    /// The eight-character EMWIN file name `NNNxxxqq` ([EMWIN-NAME-06]).
    pub awips: Option<String>,
}

fn alnum(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Parses an EMWIN file name (with or without extension); `None` when it does not follow the
/// convention of [EMWIN-NAME-01].
#[must_use]
pub fn parse_name(text: &str) -> Option<EmwinName> {
    let stem = text.rsplit_once('.').map_or(text, |(s, _)| s);
    let parts: Vec<&str> = stem.splitn(6, '_').collect();
    let [pflag, identifier, oflag, originator, time, rest @ ..] = parts.as_slice() else {
        return None;
    };
    let pflag = match *pflag {
        "A" => 'A',
        "Z" => 'Z',
        _ => return None,
    };
    if *oflag != "C" || originator.is_empty() || !alnum(originator) || !alnum(identifier) {
        return None;
    }
    let created = NameTime::parse(time)?;
    let heading = (pflag == 'A'
        && matches!(identifier.len(), 16 | 19)
        && identifier[10..16].bytes().all(|b| b.is_ascii_digit()))
    .then(|| WmoHeading {
        ttaaii: identifier[0..6].to_owned(),
        cccc: identifier[6..10].to_owned(),
        yygggg: identifier[10..16].to_owned(),
        bbb: identifier
            .get(16..)
            .filter(|b| !b.is_empty())
            .map(str::to_owned),
    });
    let (mut sequence, mut priority, mut awips) = (None, None, None);
    if let Some(free) = rest.first() {
        let fields: Vec<&str> = free.splitn(3, '-').collect();
        if let [seq, pri, name] = fields.as_slice() {
            if seq.len() == 6 && seq.bytes().all(|b| b.is_ascii_digit()) {
                sequence = seq.parse().ok();
            }
            if let Ok(p @ 1..=4) = pri.parse::<u8>()
                && pri.len() == 1
            {
                priority = Some(p);
            }
            if name.len() == 8 && alnum(name) {
                awips = Some((*name).to_owned());
            }
        }
    }
    Some(EmwinName {
        pflag,
        identifier: (*identifier).to_owned(),
        heading,
        originator: (*originator).to_owned(),
        created,
        sequence,
        priority,
        awips,
    })
}

// ---- ZIP. ----

/// Why an archive or one of its entries was not expanded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZipError {
    /// No end of central directory record at the end of the data.
    NoEndRecord,
    /// A multi-disk or ZIP64 archive.
    Unsupported,
    /// A structure reaches past the data or overlaps another.
    Truncated,
    /// A header signature is wrong.
    BadSignature,
    /// More entries than `max_entries`.
    TooManyEntries,
    /// An entry larger than `max_entry_octets`.
    EntryTooLarge,
    /// The total expanded size passes `max_total_octets`.
    TotalTooLarge,
    /// An encrypted entry.
    Encrypted,
    /// A compression method other than stored or deflated.
    UnsupportedMethod,
    /// The DEFLATE stream is damaged or does not have the declared size.
    BadData,
    /// The CRC-32 of the expanded entry differs from the declared one.
    BadCrc,
}

impl ZipError {
    /// Stable reason text (product record and tests).
    #[must_use]
    pub fn reason(self) -> &'static str {
        match self {
            Self::NoEndRecord => "zip: no end of central directory",
            Self::Unsupported => "zip: multi-disk or zip64 archive",
            Self::Truncated => "zip: truncated or inconsistent structure",
            Self::BadSignature => "zip: bad header signature",
            Self::TooManyEntries => "zip: entry count limit",
            Self::EntryTooLarge => "zip: entry size limit",
            Self::TotalTooLarge => "zip: total size limit",
            Self::Encrypted => "zip: encrypted entry",
            Self::UnsupportedMethod => "zip: unsupported compression method",
            Self::BadData => "zip: damaged compressed data",
            Self::BadCrc => "zip: crc-32 mismatch",
        }
    }

    /// A limit of [`EmwinLimits`] refused it (as opposed to damage or an unsupported feature).
    #[must_use]
    pub fn is_limit(self) -> bool {
        matches!(
            self,
            Self::TooManyEntries | Self::EntryTooLarge | Self::TotalTooLarge
        )
    }
}

/// One entry of an archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZipEntry {
    /// The entry name as stored (metadata only, never a path).
    pub name: Vec<u8>,
    /// Compression method.
    pub method: u16,
    /// Declared CRC-32.
    pub crc32: u32,
    /// The expanded content, or why it was not expanded.
    pub content: Result<Vec<u8>, ZipError>,
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    data.get(at..at + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    data.get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// CRC-32 of `data` ([EMWIN-ZIP-06]): the CRC-32 of PNG chunks, shared with the PNG encoder
/// (`swr_plugin::png::crc32`, the same polynomial as [`CRC32_POLYNOMIAL`]).
#[must_use]
pub fn crc32(data: &[u8]) -> u32 {
    swr_plugin::png::crc32(data)
}

/// The end of central directory record: its offset, the entry count, and the central directory
/// range.
fn end_record(data: &[u8]) -> Result<(usize, usize, usize, usize), ZipError> {
    if data.len() < EOCD_OCTETS {
        return Err(ZipError::NoEndRecord);
    }
    let last = data.len() - EOCD_OCTETS;
    let first = last.saturating_sub(usize::from(u16::MAX));
    let at = (first..=last)
        .rev()
        .find(|&at| {
            u32_at(data, at) == Some(EOCD_SIGNATURE)
                && u16_at(data, at + 20).map(usize::from) == Some(last - at)
        })
        .ok_or(ZipError::NoEndRecord)?;
    let field = |o| u16_at(data, at + o).ok_or(ZipError::Truncated);
    let (disk, cd_disk, on_disk, entries) = (field(4)?, field(6)?, field(8)?, field(10)?);
    let size = u32_at(data, at + 12).ok_or(ZipError::Truncated)?;
    let offset = u32_at(data, at + 16).ok_or(ZipError::Truncated)?;
    if disk != 0
        || cd_disk != 0
        || on_disk != entries
        || entries == u16::MAX
        || size == u32::MAX
        || offset == u32::MAX
    {
        return Err(ZipError::Unsupported);
    }
    let (size, offset) = (
        usize::try_from(size).map_err(|_| ZipError::Truncated)?,
        usize::try_from(offset).map_err(|_| ZipError::Truncated)?,
    );
    if offset.checked_add(size).is_none_or(|end| end > at) {
        return Err(ZipError::Truncated);
    }
    Ok((at, usize::from(entries), offset, offset + size))
}

/// Reads the archive in `data` ([EMWIN-ZIP-01] to [EMWIN-ZIP-06]) within `limits`. The structure
/// is checked first; then each entry is expanded on its own, so a damaged or refused entry does
/// not hide the others. Sizes are checked before anything is allocated; at most
/// `limits.max_total_octets` are expanded in all.
///
/// # Errors
///
/// When the archive's structure cannot be read or it has more than `limits.max_entries` entries.
pub fn read_zip(data: &[u8], limits: &EmwinLimits) -> Result<Vec<ZipEntry>, ZipError> {
    let (_, count, cd_start, cd_end) = end_record(data)?;
    if count > limits.max_entries {
        return Err(ZipError::TooManyEntries);
    }
    let mut entries = Vec::with_capacity(count);
    let mut total = 0usize;
    let mut at = cd_start;
    for _ in 0..count {
        if at + CENTRAL_OCTETS > cd_end {
            return Err(ZipError::Truncated);
        }
        if u32_at(data, at) != Some(CENTRAL_SIGNATURE) {
            return Err(ZipError::BadSignature);
        }
        let field = |o| {
            u16_at(data, at + o)
                .map(usize::from)
                .ok_or(ZipError::Truncated)
        };
        let word = |o| u32_at(data, at + o).ok_or(ZipError::Truncated);
        let flags = u16_at(data, at + 8).ok_or(ZipError::Truncated)?;
        let method = u16_at(data, at + 10).ok_or(ZipError::Truncated)?;
        let (crc, packed, size, local) = (word(16)?, word(20)?, word(24)?, word(42)?);
        let (name_len, extra_len, comment_len) = (field(28)?, field(30)?, field(32)?);
        let name_at = at + CENTRAL_OCTETS;
        let next = name_at + name_len + extra_len + comment_len;
        if next > cd_end {
            return Err(ZipError::Truncated);
        }
        let name = data[name_at..name_at + name_len].to_vec();
        at = next;
        let content = entry(
            &data[..cd_start],
            Declared {
                flags,
                method,
                crc,
                packed,
                size,
                local,
            },
            limits,
            &mut total,
        );
        entries.push(ZipEntry {
            name,
            method,
            crc32: crc,
            content,
        });
    }
    Ok(entries)
}

/// What the central directory declares for one entry.
#[derive(Clone, Copy)]
struct Declared {
    flags: u16,
    method: u16,
    crc: u32,
    packed: u32,
    size: u32,
    local: u32,
}

/// One entry: its local header, then its data, expanded and verified. `data` ends where the
/// central directory starts: a local header or data reaching into it is refused.
fn entry(
    data: &[u8],
    d: Declared,
    limits: &EmwinLimits,
    total: &mut usize,
) -> Result<Vec<u8>, ZipError> {
    if d.flags & FLAG_ENCRYPTED != 0 {
        return Err(ZipError::Encrypted);
    }
    if d.method != METHOD_STORED && d.method != METHOD_DEFLATED {
        return Err(ZipError::UnsupportedMethod);
    }
    if d.packed == u32::MAX || d.size == u32::MAX || d.local == u32::MAX {
        return Err(ZipError::Unsupported);
    }
    let (Ok(packed), Ok(size), Ok(local)) = (
        usize::try_from(d.packed),
        usize::try_from(d.size),
        usize::try_from(d.local),
    ) else {
        return Err(ZipError::Truncated);
    };
    if size > limits.max_entry_octets {
        return Err(ZipError::EntryTooLarge);
    }
    if total.saturating_add(size) > limits.max_total_octets {
        return Err(ZipError::TotalTooLarge);
    }
    if local.saturating_add(LOCAL_OCTETS) > data.len() {
        return Err(ZipError::Truncated);
    }
    if u32_at(data, local) != Some(LOCAL_SIGNATURE) {
        return Err(ZipError::BadSignature);
    }
    let name_len = usize::from(u16_at(data, local + 26).ok_or(ZipError::Truncated)?);
    let extra_len = usize::from(u16_at(data, local + 28).ok_or(ZipError::Truncated)?);
    let (method, crc) = (d.method, d.crc);
    let start = local + LOCAL_OCTETS + name_len + extra_len;
    let packed_data = start
        .checked_add(packed)
        .filter(|&end| end <= data.len())
        .map(|end| &data[start..end])
        .ok_or(ZipError::Truncated)?;
    let content = if method == METHOD_STORED {
        if packed != size {
            return Err(ZipError::BadData);
        }
        packed_data.to_vec()
    } else {
        // The limit is the declared size: a stream that expands further is refused, never grown.
        match miniz_oxide::inflate::decompress_to_vec_with_limit(packed_data, size) {
            Ok(out) if out.len() == size => out,
            _ => return Err(ZipError::BadData),
        }
    };
    if crc32(&content) != crc {
        return Err(ZipError::BadCrc);
    }
    *total += size;
    Ok(content)
}

// ---- Extraction. ----

/// What one EMWIN file gave.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Extraction {
    /// The products, in order.
    pub products: Vec<EmwinProduct>,
    /// The file's name followed the convention.
    pub name_parsed: bool,
    /// The file was an archive that was expanded (entries may still have been refused).
    pub archive_read: bool,
    /// The archive or the file could not be read (structure damaged, unsupported).
    pub damaged: bool,
    /// Archives or entries refused by a limit.
    pub limit_refusals: u64,
    /// Entries not delivered expanded (damaged, refused or unsupported).
    pub rejected: u64,
    /// Nested archives delivered raw.
    pub nested: u64,
    /// Entry names with a path separator, a parent reference, a leading dot or a control
    /// character.
    pub unsafe_names: u64,
}

/// The extension of an entry name: after the last path separator and the last dot, uppercase,
/// 1–8 letters or digits.
fn entry_extension(name: &[u8]) -> Option<String> {
    let base = name
        .rsplit(|&b| b == b'/' || b == b'\\')
        .next()
        .unwrap_or(name);
    let dot = base.iter().rposition(|&b| b == b'.')?;
    let ext = &base[dot + 1..];
    (!ext.is_empty() && ext.len() <= 8 && ext.iter().all(u8::is_ascii_alphanumeric))
        .then(|| String::from_utf8_lossy(ext).to_ascii_uppercase())
}

fn unsafe_entry_name(name: &[u8]) -> bool {
    name.is_empty()
        || name.first() == Some(&b'.')
        || name
            .iter()
            .any(|&b| b < 0x20 || b == 0x7f || matches!(b, b'/' | b'\\' | b':'))
        || name.windows(2).any(|w| w == b"..")
}

fn graphic_signature(bytes: &[u8]) -> Option<&'static str> {
    GRAPHIC_SIGNATURES
        .iter()
        .find(|(sig, _)| bytes.starts_with(sig))
        .map(|&(_, ext)| ext)
}

fn is_archive(bytes: &[u8]) -> bool {
    bytes.starts_with(&LOCAL_SIGNATURE.to_le_bytes())
}

/// The record fields common to every product of `file`.
fn base_record(
    file: &ReconstructedFile,
    name: Option<&EmwinName>,
    compression: Option<u8>,
) -> ProductRecord {
    let mut r = source_record(file);
    if let Some(c) = compression {
        r.set("emwin.compression", &c.to_string());
    }
    match name {
        Some(n) => {
            r.set("transmitted", &n.created.rfc3339());
            r.set("transmitted.zone", "UTC (assumed, EMWIN-NAME-05)");
            r.set("emwin.pflag", &n.pflag.to_string());
            r.set("emwin.identifier", &n.identifier);
            if let Some(h) = &n.heading {
                r.set("emwin.ttaaii", &h.ttaaii);
                r.set("emwin.cccc", &h.cccc);
                r.set("emwin.yygggg", &h.yygggg);
                if let Some(bbb) = &h.bbb {
                    r.set("emwin.bbb", bbb);
                }
            }
            r.set("emwin.originator", &n.originator);
            if let Some(s) = n.sequence {
                r.set("emwin.sequence", &format!("{s:06}"));
            }
            if let Some(p) = n.priority {
                r.set("emwin.priority", &p.to_string());
            }
            if let Some(a) = &n.awips {
                r.set("emwin.awips", a);
            }
        }
        None => r.set("emwin.name", "not parsed"),
    }
    r
}

/// One EMWIN product: its kind and the product ready to leave the stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmwinProduct {
    /// Kind.
    pub kind: EmwinKind,
    /// The product (name, unit type `emwin-<kind>`, original bytes, status, record).
    pub product: Product,
}

fn product(
    name: String,
    kind: EmwinKind,
    bytes: Vec<u8>,
    status: ProductStatus,
    reason: Option<&str>,
    record: ProductRecord,
) -> EmwinProduct {
    let unit_kind = format!("{PRODUCT_PREFIX}-{}", kind.name());
    EmwinProduct {
        kind,
        product: Product::build(name, unit_kind, bytes, status, reason, record),
    }
}

/// The products of one EMWIN file (a pure function of the file and the limits).
#[must_use]
pub fn extract(file: &ReconstructedFile, limits: &EmwinLimits) -> Extraction {
    let mut out = Extraction::default();
    let stem = stem(file);
    let headers = file.headers().ok();
    let annotation = headers.as_ref().and_then(LritHeaders::annotation);
    let parsed = annotation.and_then(parse_name);
    out.name_parsed = parsed.is_some();
    let noaa = headers.as_ref().and_then(noaa_header);
    let compression = noaa.map(|n| n.compression);
    let file_type = headers.as_ref().map(|h| h.primary.file_type);
    let data = file.data_field();
    let record = || base_record(file, parsed.as_ref(), compression);
    let incomplete = !file.complete || !file.filled.is_empty();

    if headers.is_none() {
        out.damaged = true;
        out.products.push(product(
            format!("{stem}.BIN"),
            EmwinKind::Unknown,
            file.bytes.clone(),
            ProductStatus::NotExtracted,
            Some("lrit headers do not parse"),
            record(),
        ));
        return out;
    }

    match compression {
        Some(COMPRESSION_ZIP) if incomplete => {
            // A hole in an archive: its members cannot be verified.
            out.rejected += 1;
            out.products.push(product(
                format!("{stem}.ZIS"),
                EmwinKind::Unknown,
                data.to_vec(),
                ProductStatus::NotExtracted,
                Some("archive incomplete"),
                record(),
            ));
        }
        Some(COMPRESSION_ZIP) => match read_zip(data, limits) {
            Err(e) => {
                if e.is_limit() {
                    out.limit_refusals += 1;
                } else {
                    out.damaged = true;
                }
                out.rejected += 1;
                out.products.push(product(
                    format!("{stem}.ZIS"),
                    EmwinKind::Unknown,
                    data.to_vec(),
                    ProductStatus::NotExtracted,
                    Some(e.reason()),
                    record(),
                ));
            }
            Ok(entries) => {
                out.archive_read = true;
                members(&mut out, &stem, entries, data, &record);
            }
        },
        Some(COMPRESSION_NONE) | None => {
            let (kind, ext) = if let Some(ext) = graphic_signature(data) {
                (EmwinKind::Graphic, ext)
            } else if is_archive(data) {
                out.nested += 1;
                (EmwinKind::Unknown, "ZIS")
            } else if file_type == Some(FILE_TYPE_EMWIN) {
                (EmwinKind::Text, EXTENSION_TEXT)
            } else {
                (EmwinKind::Unknown, "BIN")
            };
            let status = if incomplete {
                ProductStatus::Incomplete
            } else {
                ProductStatus::Complete
            };
            out.products.push(product(
                format!("{stem}.{ext}"),
                kind,
                data.to_vec(),
                status,
                incomplete.then_some("file incomplete"),
                record(),
            ));
        }
        Some(_) => {
            out.products.push(product(
                format!("{stem}.BIN"),
                EmwinKind::Unknown,
                data.to_vec(),
                ProductStatus::NotExtracted,
                Some("unknown noaa_specific_compression"),
                record(),
            ));
        }
    }
    out
}

/// The members of a read archive; the archive itself, raw, after them when one was refused.
fn members(
    out: &mut Extraction,
    stem: &str,
    entries: Vec<ZipEntry>,
    data: &[u8],
    record: &dyn Fn() -> ProductRecord,
) {
    let mut refused: Option<ZipError> = None;
    let several = entries.len() > 1;
    for (index, entry) in entries.into_iter().enumerate() {
        let unsafe_name = unsafe_entry_name(&entry.name);
        if unsafe_name {
            out.unsafe_names += 1;
        }
        let content = match entry.content {
            Ok(c) => c,
            Err(e) => {
                out.rejected += 1;
                if e.is_limit() {
                    out.limit_refusals += 1;
                }
                refused.get_or_insert(e);
                continue;
            }
        };
        let ext = entry_extension(&entry.name);
        let (kind, ext) = match ext.as_deref() {
            Some(e) if EXTENSIONS_ARCHIVE.contains(&e) => (EmwinKind::Unknown, e.to_owned()),
            _ if is_archive(&content) => (EmwinKind::Unknown, "ZIS".to_owned()),
            Some(EXTENSION_TEXT) => (EmwinKind::Text, EXTENSION_TEXT.to_owned()),
            Some(e) if EXTENSIONS_GRAPHIC.contains(&e) => (EmwinKind::Graphic, e.to_owned()),
            Some(e) => (EmwinKind::Unknown, e.to_owned()),
            None => (EmwinKind::Unknown, "BIN".to_owned()),
        };
        if is_archive(&content) || EXTENSIONS_ARCHIVE.contains(&ext.as_str()) {
            out.nested += 1;
        }
        let name = if several && index > 0 {
            format!("{stem}-{index}.{ext}")
        } else {
            format!("{stem}.{ext}")
        };
        let mut r = record();
        r.set("emwin.entry.index", &index.to_string());
        r.set_bytes("emwin.entry.name", &entry.name);
        if unsafe_name {
            r.set("emwin.entry.name_unsafe", "true");
        }
        r.set("emwin.entry.method", &entry.method.to_string());
        r.set("emwin.entry.crc32", &format!("{:08x}", entry.crc32));
        out.products.push(product(
            name,
            kind,
            content,
            ProductStatus::Complete,
            None,
            r,
        ));
    }
    if let Some(e) = refused {
        out.products.push(product(
            format!("{stem}.ZIS"),
            EmwinKind::Unknown,
            data.to_vec(),
            ProductStatus::NotExtracted,
            Some(e.reason()),
            record(),
        ));
    }
}

// ---- Handler. ----

/// Counters of the EMWIN handler.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EmwinStatus {
    /// EMWIN files received.
    pub files: u64,
    /// Files whose data field was a ZIP archive that was read.
    pub archives: u64,
    /// Products delivered, per kind (order of [`EmwinKind::ALL`]); the `unknown` column counts the
    /// unknown kinds, nested archives and containers delivered raw.
    pub products: [u64; 3],
    /// Products delivered incomplete or not extracted.
    pub products_incomplete: u64,
    /// Products (archive entries or archives) not delivered expanded: damaged, unsupported or
    /// refused by a limit; the container leaves raw instead.
    pub products_rejected: u64,
    /// Files whose archive or headers could not be read.
    pub damaged_files: u64,
    /// Archives or entries refused by a limit.
    pub limit_refusals: u64,
    /// Nested archives delivered raw, not expanded.
    pub nested_archives: u64,
    /// Archive entry names with a path separator, parent reference, leading dot or control
    /// character (never used as a name).
    pub unsafe_entry_names: u64,
    /// Files whose name did not follow the EMWIN convention.
    pub unparsed_names: u64,
    /// Units the output refused or that could not be built.
    pub output_failures: u64,
    /// Products made and not delivered because the reception does not store their kind, per kind
    /// (order of [`EmwinKind::ALL`]; task 255). A file whose every kind is dropped never reaches
    /// the handler: it is counted by the file reconstruction stage.
    pub not_stored: [u64; 3],
    /// Complete text products offered to the search database although their raw copy is not
    /// stored (task 386); they are also in `not_stored`.
    pub text_decoded_only: u64,
}

/// The statistics cell of the EMWIN handler.
pub type EmwinReport = Published<EmwinStatus>;

/// What takes a complete EMWIN text product (name and bytes) out of the stage: it must return at
/// once and never wait (task 212: reception never waits for storage).
pub type BulletinSink = Arc<dyn Fn(&str, &[u8]) + Send + Sync>;

/// The shared, optional hand-off of the EMWIN text products to a consumer outside the plugin (the
/// bulletin retention of the application, task 212). Without a sink nothing is offered.
#[derive(Default)]
pub struct BulletinTap {
    sink: RwLock<Option<BulletinSink>>,
    /// The consumer of the text products whose raw copy is not stored (task 386): they go to the
    /// search database only.
    index_only: RwLock<Option<BulletinSink>>,
}

impl BulletinTap {
    /// An empty tap.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the consumer; it replaces the previous one.
    pub fn set(&self, sink: BulletinSink) {
        *self
            .sink
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(sink);
    }

    /// Sets the consumer of the text products that are decoded without being stored; it replaces
    /// the previous one.
    pub fn set_index_only(&self, sink: BulletinSink) {
        *self
            .index_only
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(sink);
    }

    /// Offers one product whose raw copy is not stored to its consumer, if any; returns whether
    /// there was one. The consumer does not block.
    pub fn offer_index_only(&self, name: &str, bytes: &[u8]) -> bool {
        let sink = self
            .index_only
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        sink.is_some_and(|sink| {
            sink(name, bytes);
            true
        })
    }

    /// Offers one product to the consumer, if any. The consumer does not block.
    pub fn offer(&self, name: &str, bytes: &[u8]) {
        let sink = self
            .sink
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(sink) = sink {
            sink(name, bytes);
        }
    }
}

/// The EMWIN product handler.
pub struct EmwinHandler {
    limits: EmwinLimits,
    report: Arc<EmwinReport>,
    tap: Arc<BulletinTap>,
    status: EmwinStatus,
    sequence: u64,
    /// Kinds delivered (order of [`EmwinKind::ALL`]; task 255).
    keep: [bool; 3],
    /// Task 386: the text products are decoded for the search database although they are not
    /// stored.
    text_index_only: bool,
}

/// The stored kind of an EMWIN product kind ([`crate::selection::PRODUCT_TYPES`]).
#[must_use]
pub fn stored_kind(kind: EmwinKind) -> StoredKind {
    match kind {
        EmwinKind::Text => StoredKind::EmwinText,
        EmwinKind::Graphic => StoredKind::EmwinGraphics,
        EmwinKind::Unknown => StoredKind::Other,
    }
}

impl EmwinHandler {
    /// A handler publishing into `report`.
    #[must_use]
    pub fn new(limits: EmwinLimits, report: Arc<EmwinReport>) -> Self {
        Self {
            limits,
            report,
            tap: Arc::new(BulletinTap::new()),
            status: EmwinStatus::default(),
            sequence: 0,
            keep: [true; 3],
            text_index_only: false,
        }
    }

    /// The same handler offering its complete text products to `tap` (task 212).
    #[must_use]
    pub fn with_tap(mut self, tap: Arc<BulletinTap>) -> Self {
        self.tap = tap;
        self
    }

    /// The builder to register with `FileReconstructionFactory::with_handler`.
    #[must_use]
    pub fn builder(limits: EmwinLimits, report: Arc<EmwinReport>) -> HandlerBuilder {
        Arc::new(move || {
            Box::new(Self::new(limits, Arc::clone(&report))) as Box<dyn ProductHandler>
        })
    }

    /// [`Self::builder`] whose handlers offer their complete text products to `tap`.
    #[must_use]
    pub fn builder_tapped(
        limits: EmwinLimits,
        report: Arc<EmwinReport>,
        tap: Arc<BulletinTap>,
    ) -> HandlerBuilder {
        Arc::new(move || {
            Box::new(Self::new(limits, Arc::clone(&report)).with_tap(Arc::clone(&tap)))
                as Box<dyn ProductHandler>
        })
    }
}

impl ProductHandler for EmwinHandler {
    fn kind(&self) -> ProductKind {
        ProductKind::Emwin
    }

    fn max_outputs(&self) -> usize {
        // Each entry and the raw archive, each with its record.
        2 * (self.limits.max_entries + 1)
    }

    fn max_unit(&self) -> usize {
        // An extracted entry; the raw archive is no larger than its file.
        self.limits.max_entry_octets
    }

    fn set_selection(&mut self, selection: Selection) {
        self.keep = EmwinKind::ALL.map(|k| selection.keeps(stored_kind(k)));
        self.text_index_only = selection.decodes_only(StoredKind::EmwinText);
    }

    fn handle(&mut self, file: &ReconstructedFile, output: &mut Output) -> usize {
        let x = extract(file, &self.limits);
        let s = &mut self.status;
        s.files += 1;
        s.archives += u64::from(x.archive_read);
        s.damaged_files += u64::from(x.damaged);
        s.unparsed_names += u64::from(!x.name_parsed);
        s.limit_refusals += x.limit_refusals;
        s.products_rejected += x.rejected;
        s.nested_archives += x.nested;
        s.unsafe_entry_names += x.unsafe_names;
        let mut written = 0;
        for p in &x.products {
            if !self.keep[p.kind.index()] {
                s.not_stored[p.kind.index()] += 1;
                if self.text_index_only
                    && p.kind == EmwinKind::Text
                    && p.product.status == ProductStatus::Complete
                    && self.tap.offer_index_only(&p.product.name, &p.product.bytes)
                {
                    s.text_decoded_only += 1;
                }
                continue;
            }
            s.products[p.kind.index()] += 1;
            if p.product.status == ProductStatus::Complete {
                if p.kind == EmwinKind::Text {
                    self.tap.offer(&p.product.name, &p.product.bytes);
                }
            } else {
                s.products_incomplete += 1;
            }
            let n = push_product(&p.product, output, &mut self.sequence);
            if n < 2 {
                s.output_failures += 1;
            }
            written += n;
        }
        self.report.publish(&self.status);
        written
    }

    fn reset(&mut self) {
        self.status = EmwinStatus::default();
        self.sequence = 0;
        self.report.publish(&self.status);
    }
}
