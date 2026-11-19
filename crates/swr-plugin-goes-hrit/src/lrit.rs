// SPDX-License-Identifier: GPL-3.0-or-later

//! The LRIT layer of the GOES-R HRIT broadcast (task 083): the GOES-specific header records, the
//! classification of files into product kinds, the reconstructed-file type, the rule that decides
//! whether an incomplete file is recovered, and the handler contract through which the product
//! tasks (084 EMWIN, 169 text, 085 images) receive the files of their kind.
//!
//! Each constant cites its row of `docs/protocols/lrit.md` (row id in brackets);
//! `tests/protocol_rows.rs` checks that every cited row exists. The generic records (types 0–7)
//! are parsed by `swr_decoder::lrit`.

use std::ops::Range;
use std::time::Duration;

use swr_core::ProfileId;
use swr_decoder::lrit::{LritError, LritHeaders, text};
use swr_decoder::transport::{AssembledFile, MissingPart};
use swr_plugin::Output;

use crate::selection::Selection;

/// [LRIT-0-3] `file_type_code` of image files: 0. Confirmed (S1 Table 4-2).
pub const FILE_TYPE_IMAGE: u8 = 0;
/// [LRIT-0-3] `file_type_code` of GTS messages: 1. Confirmed (S1 Table 4-2).
pub const FILE_TYPE_GTS: u8 = 1;
/// [LRIT-0-3] `file_type_code` of alphanumeric text: 2. Confirmed (S1 Table 4-2).
pub const FILE_TYPE_TEXT: u8 = 2;
/// [LRIT-CLS-08] `file_type_code` of DCS files: 130 (mission specific). Observed by task 083.
pub const FILE_TYPE_DCS: u8 = 130;
/// [LRIT-128-1] record type of the segment identification. Implementation only (S4).
pub const RECORD_SEGMENT_IDENTIFICATION: u8 = 128;
/// [LRIT-129-1] record type of the NOAA LRIT header. Implementation only (S4).
pub const RECORD_NOAA: u8 = 129;
/// [O8] record type of the header structure record, kept as an unknown record. Implementation
/// only (S4).
pub const RECORD_HEADER_STRUCTURE: u8 = 130;
/// [LRIT-CMP-02] record type of the Rice compression record: 131. Confirmed (S2).
pub const RECORD_RICE: u8 = 131;
/// [LRIT-CLS-08] NOAA `product_id` of EMWIN files: 9. Observed by task 083 (S4 handles it).
pub const PRODUCT_EMWIN: u16 = 9;
/// [LRIT-CLS-08] NOAA `product_id` of DCS files: 8. Observed by task 083.
pub const PRODUCT_DCS: u16 = 8;

/// The NOAA LRIT header (type 129).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoaaHeader<'a> {
    /// Agency signature (4 characters).
    pub agency: &'a str,
    /// Product identifier.
    pub product_id: u16,
    /// Product sub-identifier.
    pub product_sub_id: u16,
    /// Parameter.
    pub parameter: u16,
    /// NOAA-specific compression.
    pub compression: u8,
}

/// The segment identification record (type 128).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SegmentIdentification {
    /// Image identifier shared by the segments of one image.
    pub image_identifier: u16,
    /// Segment number.
    pub segment_number: u16,
    /// Start column of the segment.
    pub start_column: u16,
    /// Start line of the segment.
    pub start_line: u16,
    /// Number of segments.
    pub max_segment: u16,
    /// Columns of the full image.
    pub max_column: u16,
    /// Lines of the full image.
    pub max_line: u16,
}

/// The Rice compression record (type 131).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RiceCompression {
    /// Option flags.
    pub flags: u16,
    /// Pixels per block.
    pub pixels_per_block: u8,
    /// Scan lines per packet.
    pub scan_lines_per_packet: u8,
}

fn u16_at(p: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*p.get(at)?, *p.get(at + 1)?]))
}

/// The NOAA LRIT header of `headers`, when present and long enough.
#[must_use]
pub fn noaa_header<'a>(headers: &LritHeaders<'a>) -> Option<NoaaHeader<'a>> {
    let p = headers.find(RECORD_NOAA)?.payload();
    Some(NoaaHeader {
        agency: text(p.get(..4)?),
        product_id: u16_at(p, 4)?,
        product_sub_id: u16_at(p, 6)?,
        parameter: u16_at(p, 8)?,
        compression: *p.get(10)?,
    })
}

/// The segment identification of `headers`, when present and long enough.
#[must_use]
pub fn segment_identification(headers: &LritHeaders<'_>) -> Option<SegmentIdentification> {
    let p = headers.find(RECORD_SEGMENT_IDENTIFICATION)?.payload();
    Some(SegmentIdentification {
        image_identifier: u16_at(p, 0)?,
        segment_number: u16_at(p, 2)?,
        start_column: u16_at(p, 4)?,
        start_line: u16_at(p, 6)?,
        max_segment: u16_at(p, 8)?,
        max_column: u16_at(p, 10)?,
        max_line: u16_at(p, 12)?,
    })
}

/// The Rice compression record of `headers`, when present and long enough.
#[must_use]
pub fn rice_compression(headers: &LritHeaders<'_>) -> Option<RiceCompression> {
    let p = headers.find(RECORD_RICE)?.payload();
    Some(RiceCompression {
        flags: u16_at(p, 0)?,
        pixels_per_block: *p.get(2)?,
        scan_lines_per_packet: *p.get(3)?,
    })
}

/// The kinds of product a file is classified into (`docs/protocols/lrit.md`, Classification).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ProductKind {
    /// Image files (task 085).
    Image,
    /// EMWIN files (task 084).
    Emwin,
    /// GTS messages and alphanumeric text, administrative messages included (task 169).
    Text,
    /// DCS files (deferred after M1).
    Dcs,
    /// Anything else.
    Other,
}

impl ProductKind {
    /// Every kind, in order.
    pub const ALL: [Self; 5] = [Self::Image, Self::Emwin, Self::Text, Self::Dcs, Self::Other];

    /// Stable name, also the product type of the file unit (`lrit-<name>`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Emwin => "emwin",
            Self::Text => "text",
            Self::Dcs => "dcs",
            Self::Other => "other",
        }
    }

    /// Index in [`Self::ALL`].
    #[must_use]
    pub fn index(self) -> usize {
        self as usize
    }
}

/// The product kind of a file from its headers, never from its virtual channel or APID
/// (LRIT-CLS-05): the NOAA product identifier first (EMWIN, DCS), then the file type code.
#[must_use]
pub fn classify(headers: &LritHeaders<'_>) -> ProductKind {
    let product = noaa_header(headers).map(|n| n.product_id);
    match (product, headers.primary.file_type) {
        (Some(PRODUCT_EMWIN), _) => ProductKind::Emwin,
        (Some(PRODUCT_DCS), _) | (_, FILE_TYPE_DCS) => ProductKind::Dcs,
        (_, FILE_TYPE_IMAGE) => ProductKind::Image,
        (_, FILE_TYPE_GTS | FILE_TYPE_TEXT) => ProductKind::Text,
        _ => ProductKind::Other,
    }
}

/// A reconstructed LRIT/HRIT file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReconstructedFile {
    /// Virtual channel of its packets (a transport attribute, not a classification).
    pub channel: u8,
    /// APID of its packets.
    pub apid: u16,
    /// File counter of its transport header.
    pub file_counter: u16,
    /// The file as transmitted (header records then data field), unmodified; when an incomplete
    /// uncompressed file is recovered, the fill is inserted where packets are missing and listed
    /// in `filled`. A compressed file keeps its received data here, without fill.
    pub bytes: Vec<u8>,
    /// The decompressed copy of a Rice-compressed file (task 202): the header records, unchanged
    /// but for the primary header's data field length (LRIT-FILE-04), then the decompressed data
    /// field, with the fill of a recovered file. `None` for an uncompressed file and for a
    /// compressed one that is not decompressed (`compressed` true).
    pub decompressed: Option<Vec<u8>>,
    /// The data field is compressed.
    pub compressed: bool,
    /// Product kind.
    pub kind: ProductKind,
    /// File name: the annotation text, or a name made from the stream and file counter.
    pub name: String,
    /// Every packet arrived.
    pub complete: bool,
    /// Where packets are missing (offsets in the received data, before any fill).
    pub missing: Vec<MissingPart>,
    /// Octet ranges of [`Self::content`] that are fill, not received data.
    pub filled: Vec<Range<usize>>,
    /// Stream time of the first and last packets, when known.
    pub first_time: Option<Duration>,
    /// Stream time of the last packet.
    pub last_time: Option<Duration>,
}

impl ReconstructedFile {
    /// The parsed headers.
    ///
    /// # Errors
    ///
    /// When the headers do not parse (never for a file delivered by the stage).
    pub fn headers(&self) -> Result<LritHeaders<'_>, LritError> {
        LritHeaders::parse(&self.bytes)
    }

    /// The data field as received (after the headers).
    #[must_use]
    pub fn data_field(&self) -> &[u8] {
        self.headers()
            .ok()
            .and_then(|h| self.bytes.get(h.len()..))
            .unwrap_or(&[])
    }

    /// The file a product is made from: the decompressed copy when there is one, else `bytes`.
    #[must_use]
    pub fn content(&self) -> &[u8] {
        self.decompressed.as_deref().unwrap_or(&self.bytes)
    }
}

/// Octet value of the fill of a recovered file (zero, black in an image).
pub const FILL_OCTET: u8 = 0;

/// What the recovery rule decided for an assembled file.
#[derive(Debug, PartialEq, Eq)]
pub enum Recovery {
    /// Complete: the bytes as received.
    Complete,
    /// Recovered: the fill to insert, as (offset in the received data, octets), in order.
    Recovered(Vec<(usize, usize)>),
    /// Not recoverable: discarded.
    Discarded(&'static str),
}

/// The recovery rule of uncompressed files (`docs/modules/swr-plugin-goes-hrit.md#file-reconstruction`;
/// Rice-compressed images follow [`crate::decompression::decompress`]): an incomplete
/// file is recovered only when `fill_missing` is on, its headers parse, it is an uncompressed image
/// (file type 0, image structure present, compression flag 0) — a text, EMWIN or DCS file with a
/// hole is useless and a compressed one is recovered after decompression or not at all — and the size of each
/// missing part is determined: the data field length of the primary header gives the total; one
/// missing part takes all of it; several take `packets × segment size` each when every received
/// segment but the first and last has the same size and the sum matches. Otherwise it is
/// discarded.
#[must_use]
pub fn recovery(file: &AssembledFile<'_>, fill_missing: bool, max_octets: usize) -> Recovery {
    if file.complete() {
        return Recovery::Complete;
    }
    if !fill_missing {
        return Recovery::Discarded("incomplete; recovery is off");
    }
    let Ok(headers) = LritHeaders::parse(file.data) else {
        return Recovery::Discarded("headers missing or damaged");
    };
    let structure = headers.image_structure();
    if headers.primary.file_type != FILE_TYPE_IMAGE
        || structure.is_none_or(|s| s.compression != 0)
        || headers.find(RECORD_RICE).is_some()
    {
        return Recovery::Discarded("not an uncompressed image");
    }
    let bits = headers.primary.data_field_bits;
    if bits % 8 != 0 {
        return Recovery::Discarded("data field not in whole octets");
    }
    let Some(total) = usize::try_from(bits / 8)
        .ok()
        .and_then(|d| d.checked_add(headers.len()))
        .filter(|&t| t <= max_octets && t >= file.data.len())
    else {
        return Recovery::Discarded("declared length impossible");
    };
    let absent = total - file.data.len();
    match file.missing {
        [] => Recovery::Discarded("nothing to fill"),
        [one] => Recovery::Recovered(vec![(one.at, absent)]),
        parts => {
            let inner = file.segments.get(1..file.segments.len().saturating_sub(1));
            let size = inner.and_then(|s| s.first()).map(|s| s.len);
            let Some(size) = size.filter(|&n| inner.is_some_and(|s| s.iter().all(|x| x.len == n)))
            else {
                return Recovery::Discarded("segment size not uniform");
            };
            let mut sizes = Vec::with_capacity(parts.len());
            let mut sum = 0usize;
            for p in parts {
                let Some(n) = p
                    .packets
                    .and_then(|k| usize::try_from(k).ok())
                    .and_then(|k| k.checked_mul(size))
                else {
                    return Recovery::Discarded("unknown number of missing packets");
                };
                sum = sum.saturating_add(n);
                sizes.push((p.at, n));
            }
            if sum == absent {
                Recovery::Recovered(sizes)
            } else {
                Recovery::Discarded("missing sizes do not match the declared length")
            }
        }
    }
}

/// The handler contract: a product task registers a handler for one kind; the file
/// reconstruction stage gives it every file of that kind, complete or recovered, and the handler
/// writes its products into the stage's output (at most `max_outputs` units per file). Files of a
/// kind without a handler are forwarded as LRIT file units and counted as unhandled.
///
/// A handler that holds products across files (the image handler of task 085 joins segments) also
/// receives the stream time ([`Self::tick`]) and the end of the stream ([`Self::flush`]); the
/// methods added by task 085 have defaults that hold nothing, so the handlers of tasks 084 and 169
/// are unchanged.
pub trait ProductHandler: Send {
    /// The kind handled.
    fn kind(&self) -> ProductKind;

    /// Most units written per file, and per call of [`Self::tick`].
    fn max_outputs(&self) -> usize;

    /// Largest unit the handler writes, in octets; 0 when no unit is larger than the file it
    /// comes from (the stage's file limit). The stage declares the larger of the two on its output
    /// port (task 229).
    fn max_unit(&self) -> usize {
        0
    }

    /// The performance profile of the station, given once when the stage is built, before
    /// [`Self::max_outputs`] is read.
    fn set_profile(&mut self, _profile: ProfileId) {}

    /// The kinds the reception stores (task 255), given once when the stage is built. A handler
    /// whose products are of several kinds writes only those `selection` keeps, and counts the
    /// others; the default keeps everything it makes.
    fn set_selection(&mut self, _selection: Selection) {}

    /// Handles one file; returns the units written.
    fn handle(&mut self, file: &ReconstructedFile, output: &mut Output) -> usize;

    /// The stream time reached `now` (once per packet that carries a time): the handler may
    /// write what is due, at most [`Self::max_outputs`] units; returns the units written.
    fn tick(&mut self, _now: Duration, _output: &mut Output) -> usize {
        0
    }

    /// End of the stream: writes what the handler holds, as far as `output` has room; returns the
    /// units written. [`Self::pending`] tells whether something is left for another call.
    fn flush(&mut self, _output: &mut Output) -> usize {
        0
    }

    /// Something is still held (see [`Self::flush`]).
    fn pending(&self) -> bool {
        false
    }

    /// Images delivered so far, for a handler that delivers images (the well-known counter
    /// `images_received`).
    fn images_received(&self) -> Option<u64> {
        None
    }

    /// Back to a new handler.
    fn reset(&mut self) {}
}

/// A file name from the annotation (characters outside letters, digits, `.`, `_`, `-` replaced by
/// `_`, at most 255 octets), or `<channel>-<apid>-<counter>.lrit` without one.
#[must_use]
pub fn file_name(headers: Option<&LritHeaders<'_>>, file: &AssembledFile<'_>) -> String {
    let annotation = headers.and_then(LritHeaders::annotation).unwrap_or("");
    let mut name: String = annotation
        .chars()
        .take(255)
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if name.is_empty() || name.starts_with('.') {
        name = format!(
            "vc{}-apid{}-file{}.lrit",
            file.channel, file.apid, file.file_counter
        );
    }
    name
}
