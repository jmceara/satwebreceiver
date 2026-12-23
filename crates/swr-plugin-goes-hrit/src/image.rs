// SPDX-License-Identifier: GPL-3.0-or-later

//! HRIT image processing (task 085): the product handler of the image kind. It receives the
//! reconstructed files classified as images (file type 0: the ABI imagery of the satellites and the
//! NWS charts), groups the segments of one image, places each by its documented position, closes
//! the image when every segment arrived, when a newer image of the same product starts, when it
//! times out, when the open-image limit needs its room, or at the end of the stream, and delivers
//! it as a **lossless PNG** ([`crate::png`]) at the bit depth transmitted, with its product record
//! ([`crate::product`]). Every image file is also forwarded unchanged as an `lrit-image` unit (the
//! LRIT file as the stage delivered it before this handler existed), so the original files stay
//! available when the reception stores them ([`crate::selection`], task 255: not with
//! `storage.keepOnlyImages`, the default); otherwise they are counted and never copied.
//!
//! Nothing is adjusted: pixel values are written as transmitted; the calibration table (image data
//! function), the navigation record and the ancillary text are copied verbatim into the record, never
//! applied. Missing segments and missing lines are fill ([`FILL_VALUE`]); such an image is
//! delivered `incomplete` with the list of missing parts and is never marked complete.
//!
//! A pure transformation: no disk or network I/O. Identifiers cite their rows of
//! `docs/protocols/lrit.md` (row id in brackets; `tests/protocol_rows.rs` checks that each cited row
//! exists). Header values from the air are untrusted: dimensions and positions are checked against
//! [`ImageLimits`] before any allocation, inconsistent segments are rejected and counted, names are
//! built from validated characters only, unknown identifiers stay raw values in the record, and no
//! input panics. Memory: at most `max_open` images in assembly, each at most
//! `max_columns` × `max_lines` samples, plus one encoded image at a time.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use swr_core::{FileUnit, MAX_FILE_UNIT_BOUND, ProfileId, Unit};
use swr_decoder::lrit::LritHeaders;
use swr_plugin::Output;

use crate::file_reconstruction::HandlerBuilder;
use crate::image_encoder::{Done, Encoder, Job, Meta};
use crate::lrit::{
    FILL_OCTET, ProductHandler, ProductKind, ReconstructedFile, SegmentIdentification, noaa_header,
    segment_identification,
};
use crate::png::{png_depth, sample_octets};
use crate::product::{Product, ProductRecord, ProductStatus, push_product, stem};
use crate::report::Published;
use crate::selection::{Selection, StoredKind};
use crate::text::{PRODUCT_NWS, time_stamp_rfc3339};

/// [LRIT-IMG-01] number of the first segment of a segmented image: 0. Observed on the 190 ABI
/// files of the capture of task 200 (open item O10, resolved).
pub const FIRST_SEGMENT: u16 = 0;
/// [LRIT-IMG-07] NOAA `product_id` of the ABI imagery of the first GOES-R satellite (number 16): the
/// product id is the satellite number, up to 19 (LRIT-CLS-02). Confirmed for 18 and 19 on the capture of
/// task 200.
pub const PRODUCT_GOES_FIRST: u16 = 16;
/// [LRIT-IMG-07] NOAA `product_id` of the ABI imagery of the last GOES-R satellite numbered (19).
pub const PRODUCT_GOES_LAST: u16 = 19;
/// [LRIT-IMG-19] number of the first segment of a relayed Himawari image: 1.
pub const FIRST_SEGMENT_HIMAWARI: u16 = 1;
/// [LRIT-IMG-16] NOAA `product_id` of the Himawari full disks the broadcast relays: 43.
pub const PRODUCT_HIMAWARI: u16 = 43;
/// [LRIT-IMG-16] the satellite of product 43: the operational Himawari since 2022-12-13. No header
/// of the file carries the number of the satellite.
pub const SATELLITE_HIMAWARI: &str = "HIMAWARI-9";
/// [LRIT-IMG-17] start of the file name of a Himawari full disk; the band code follows it.
pub const HIMAWARI_FULL_DISK: &str = "IMG_DK01";
/// [LRIT-IMG-17] the band codes of the Himawari file names, as JMA writes them.
pub const HIMAWARI_BANDS: [&str; 15] = [
    "VIS", "IR1", "IR2", "IR3", "IR4", "B04", "B05", "B06", "B07", "B09", "B10", "B11", "B12",
    "B14", "B16",
];
/// [LRIT-IMG-09] largest number of columns of an image of the broadcast: 5 424 (a full disk at 2 km).
pub const MAX_COLUMNS: usize = 5_424;
/// [LRIT-IMG-09] largest number of lines of an image of the broadcast: 5 424 (a full disk at 2 km).
pub const MAX_LINES: usize = 5_424;
/// [LRIT-IMG-03] separator of the `key = value` pairs of the ancillary text.
pub const ANCILLARY_SEPARATOR: char = ';';
/// [LRIT-IMG-03] ancillary key of the image time (UTC, see [LRIT-IMG-08]).
pub const KEY_TIME: &str = "Time of frame start";
/// [LRIT-IMG-03] ancillary key of the satellite (`G19`).
pub const KEY_SATELLITE: &str = "Satellite";
/// [LRIT-IMG-03] ancillary key of the channel ([LRIT-IMG-05]).
pub const KEY_CHANNEL: &str = "Channel";
/// [LRIT-IMG-03] ancillary key of the region ([LRIT-IMG-04]).
pub const KEY_REGION: &str = "Region";
/// [LRIT-IMG-04] ancillary region value of the full disk, short name `FD`.
pub const REGION_FULL_DISK: &str = "Full Disk";
/// [LRIT-IMG-04] ancillary region value of the mesoscale sectors, whose number (`M1`, `M2`) is only
/// in the product field of the file name.
pub const REGION_MESOSCALE: &str = "Mesoscale";
/// [LRIT-CMP-07] first octets of the data field of an NWS image: a GIF file, delivered as received.
pub const GIF_SIGNATURE: &[u8] = b"GIF8";

/// Fill of missing segments and lines: the recovery fill of the file stage (black).
pub const FILL_VALUE: u8 = FILL_OCTET;
/// Unit type of an image assembled from ABI imagery (PNG).
pub const PRODUCT_ABI: &str = "image-abi";
/// Unit type of an NWS image (the GIF as received, or a PNG of an uncompressed one).
pub const PRODUCT_NWS_IMAGE: &str = "image-nws";
/// Unit type of an image of any other product (PNG).
pub const PRODUCT_OTHER: &str = "image-other";
/// Unit type of the original image files forwarded unchanged.
pub const ORIGINAL_KIND: &str = "lrit-image";
/// Longest list of missing line ranges kept in a record; the rest is counted.
pub const MAX_RANGES: usize = 64;

/// Limits of the image handler (documented in `docs/modules/swr-plugin-goes-hrit.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageLimits {
    /// Images in assembly at once; 0 takes the value of the performance profile
    /// ([`profile_max_open_images`]).
    pub max_open: usize,
    /// Largest number of columns accepted.
    pub max_columns: usize,
    /// Largest number of lines accepted.
    pub max_lines: usize,
    /// Stream time after the last segment of an open image when it is closed incomplete.
    pub timeout: Duration,
    /// Largest encoded image, in octets (at most the bound of a file unit).
    pub max_encoded_octets: usize,
}

impl Default for ImageLimits {
    /// Profile-driven open images, the largest image of the broadcast, 15 minutes, the file unit
    /// bound (32 MiB, ADR-022: every 8-bit image of the largest size fits, whatever its content).
    fn default() -> Self {
        Self {
            max_open: 0,
            max_columns: MAX_COLUMNS,
            max_lines: MAX_LINES,
            timeout: Duration::from_mins(15),
            max_encoded_octets: MAX_FILE_UNIT_BOUND,
        }
    }
}

/// Images in assembly at once for a profile: 3 on a Raspberry Pi 3 (at most 3 × 28 MiB of 8-bit
/// full disk), 4 on a Raspberry Pi 4 or 5, 6 elsewhere.
#[must_use]
pub fn profile_max_open_images(profile: ProfileId) -> usize {
    match profile {
        ProfileId::RaspberryPi3 => 3,
        ProfileId::RaspberryPi4 | ProfileId::RaspberryPi5 => 4,
        _ => 6,
    }
}

// ---- Description. ----

/// The family of an image file, from its NOAA `product_id`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFamily {
    /// ABI imagery of a GOES-R satellite ([LRIT-IMG-07]).
    Abi,
    /// An NWS chart (LRIT-PRD-08).
    Nws,
    /// A Himawari full disk relayed by the broadcast ([LRIT-IMG-16]).
    Himawari,
    /// Any other product, or no NOAA header.
    Other,
}

impl ImageFamily {
    /// The unit type of its images.
    #[must_use]
    pub fn unit_kind(self) -> &'static str {
        match self {
            Self::Abi => PRODUCT_ABI,
            Self::Nws => PRODUCT_NWS_IMAGE,
            Self::Himawari | Self::Other => PRODUCT_OTHER,
        }
    }

    /// The number of the first segment of its images.
    #[must_use]
    pub fn first_segment(self) -> u16 {
        match self {
            Self::Himawari => FIRST_SEGMENT_HIMAWARI,
            _ => FIRST_SEGMENT,
        }
    }
}

/// What the headers of an image file say about the image (the organization keys of
/// `docs/requirements/image-manager.md`). Values the documented rules do not give are `None`; the
/// raw header values are always in the record.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Description {
    /// `GOES-` and the satellite number, from product 16 to 19 ([LRIT-IMG-07]);
    /// [`SATELLITE_HIMAWARI`] for product 43 ([LRIT-IMG-16]).
    pub satellite: Option<String>,
    /// Product name from the file name (`CMIP`, [LRIT-IMG-06]); `NWS` for an NWS chart.
    pub product: Option<String>,
    /// `FD`, `M1`, `M2` ([LRIT-IMG-04]); the ancillary value as it is when not mapped.
    pub region: Option<String>,
    /// Region mapped by the documented rule (usable in a name).
    pub region_mapped: bool,
    /// Channel number 1–16 ([LRIT-IMG-05]); the ancillary value as it is when not a number; `None`
    /// when the product has no channel (`Channel = N/A`, [LRIT-IMG-11]). A Himawari image has the
    /// band code of JMA (`IR1`, [LRIT-IMG-17]).
    pub channel: Option<String>,
    /// Channel is a number 1–16 (usable in a name).
    pub channel_numeric: bool,
    /// Image time, `YYYY-MM-DDTHH:MM:SS[.f]Z` ([LRIT-IMG-08]), validated.
    pub time: Option<String>,
    /// NOAA `product_id`.
    pub product_id: Option<u16>,
}

impl Description {
    /// The family.
    #[must_use]
    pub fn family(&self) -> ImageFamily {
        match self.product_id {
            Some(PRODUCT_GOES_FIRST..=PRODUCT_GOES_LAST) => ImageFamily::Abi,
            Some(PRODUCT_NWS) => ImageFamily::Nws,
            Some(PRODUCT_HIMAWARI) => ImageFamily::Himawari,
            _ => ImageFamily::Other,
        }
    }

    /// The key of the product an image belongs to (a newer image of the same key supersedes an
    /// open one): satellite product, product, region and channel, when all are known.
    #[must_use]
    pub fn product_key(&self) -> Option<(u16, String, String, String)> {
        Some((
            self.product_id?,
            self.product.clone()?,
            self.region.clone()?,
            self.channel.clone()?,
        ))
    }

    /// The image name without extension when every part is known and validated:
    /// `GOES<number>_FD_CH13_20261114T170020Z` (satellite number, region, channel, time);
    /// `HIMAWARI9_FD_IR1_20261114T170000Z` for a relayed Himawari image.
    #[must_use]
    pub fn name(&self) -> Option<String> {
        let satellite = self.satellite.as_ref()?.replace('-', "");
        if !self.region_mapped {
            return None;
        }
        let region = self.region.as_ref()?;
        let channel = self.channel.as_ref()?;
        let channel = if self.channel_numeric {
            format!("CH{:02}", channel.parse::<u8>().ok()?)
        } else if self.family() == ImageFamily::Himawari {
            // One of `HIMAWARI_BANDS`.
            channel.clone()
        } else {
            return None;
        };
        let t = self.time.as_ref()?.as_bytes();
        let digits = |r: std::ops::Range<usize>| std::str::from_utf8(&t[r]).ok();
        Some(format!(
            "{satellite}_{region}_{channel}_{}{}{}T{}{}{}Z",
            digits(0..4)?,
            digits(5..7)?,
            digits(8..10)?,
            digits(11..13)?,
            digits(14..16)?,
            digits(17..19)?,
        ))
    }
}

/// The `key = value` pairs of an ancillary text ([LRIT-IMG-03]), trimmed.
#[must_use]
pub fn ancillary_pairs(text: &str) -> Vec<(&str, &str)> {
    text.split(ANCILLARY_SEPARATOR)
        .filter_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            Some((k.trim(), v.trim()))
        })
        .collect()
}

/// A UTC time `YYYY-MM-DDTHH:MM:SS[.f…]Z`, checked digit by digit.
fn valid_time(t: &str) -> bool {
    let b = t.as_bytes();
    if b.len() < 20 || b.len() > 40 || b[b.len() - 1] != b'Z' {
        return false;
    }
    let shape = b"dddd-dd-ddTdd:dd:dd";
    let head = shape.iter().zip(b).all(|(&s, &c)| {
        if s == b'd' {
            c.is_ascii_digit()
        } else {
            c == s
        }
    });
    let tail = &b[19..b.len() - 1];
    head && (tail.is_empty()
        || (tail[0] == b'.' && tail.len() > 1 && tail[1..].iter().all(u8::is_ascii_digit)))
}

/// The product and region of the product field of a GOES-R file name ([LRIT-IMG-06]): the third
/// `-` field (`CMIPF`, `CMIPM1`), less the region suffix `F`, `M1` or `M2`.
fn product_field(annotation: &str) -> Option<(String, Option<&'static str>)> {
    let field = annotation.split('-').nth(2)?;
    if field.is_empty() || !field.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    for (suffix, region) in [("M1", "M1"), ("M2", "M2"), ("F", "FD")] {
        if let Some(product) = field.strip_suffix(suffix)
            && !product.is_empty()
        {
            return Some((product.to_owned(), Some(region)));
        }
    }
    Some((field.to_owned(), None))
}

/// The channel of the mode-and-channel field of a GOES-R file name (`M6C13`, [LRIT-IMG-05]).
fn channel_field(annotation: &str) -> Option<u8> {
    let field = annotation.split('-').nth(3)?;
    let rest = field.strip_prefix('M')?;
    let at = rest.find('C')?;
    if at == 0 || !rest[..at].bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let digits = rest.get(at + 1..at + 3)?;
    let n: u8 = digits.parse().ok()?;
    (1..=16).contains(&n).then_some(n)
}

/// The value a producer writes for a pair that does not apply to the product: the Level 2+
/// products of the broadcast (`OR_ABI-L2-ACHTF`, `OR_ABI-L2-TPWF`) have `Channel = N/A` because
/// they are derived from several channels ([LRIT-IMG-11]).
fn is_not_applicable(value: &str) -> bool {
    let v = value.trim();
    v.eq_ignore_ascii_case("N/A") || v.eq_ignore_ascii_case("NA")
}

/// The band code and the time of the file name of a Himawari full disk
/// (`IMG_DK01IR1_202612231500_003`, [LRIT-IMG-17]); the time is `None` when it is not twelve digits
/// of a possible date.
fn himawari_name(annotation: &str) -> Option<(&'static str, Option<String>)> {
    let mut fields = annotation.strip_prefix(HIMAWARI_FULL_DISK)?.split('_');
    let code = fields.next()?;
    let band = HIMAWARI_BANDS.into_iter().find(|b| *b == code)?;
    let time = fields
        .next()
        .filter(|t| t.len() == 12 && t.bytes().all(|b| b.is_ascii_digit()))
        .filter(|t| {
            let within = |at: usize, range: std::ops::RangeInclusive<u8>| {
                t[at..at + 2].parse().is_ok_and(|v| range.contains(&v))
            };
            within(4, 1..=12) && within(6, 1..=31) && within(8, 0..=23) && within(10, 0..=59)
        })
        .map(|t| {
            format!(
                "{}-{}-{}T{}:{}:00Z",
                &t[..4],
                &t[4..6],
                &t[6..8],
                &t[8..10],
                &t[10..]
            )
        });
    Some((band, time))
}

/// The description of a relayed Himawari image ([LRIT-IMG-16], [LRIT-IMG-17]): everything comes from
/// the product number and the file name. A name that does not follow the rule leaves the band, the
/// region and the time unknown; the satellite is known from the product number alone.
fn describe_himawari(annotation: &str, d: &mut Description) {
    d.satellite = Some(SATELLITE_HIMAWARI.to_owned());
    if let Some((band, time)) = himawari_name(annotation) {
        d.product = Some("DK01".to_owned());
        d.region = Some("FD".to_owned());
        d.region_mapped = true;
        d.channel = Some(band.to_owned());
        d.time = time;
    }
}

/// The description of an image file from its headers.
#[must_use]
pub fn describe(headers: &LritHeaders<'_>) -> Description {
    let mut d = Description {
        product_id: noaa_header(headers).map(|n| n.product_id),
        ..Description::default()
    };
    let annotation = headers.annotation().unwrap_or("");
    if let Some(id @ PRODUCT_GOES_FIRST..=PRODUCT_GOES_LAST) = d.product_id {
        d.satellite = Some(format!("GOES-{id}"));
    }
    if d.family() == ImageFamily::Himawari {
        describe_himawari(annotation, &mut d);
        return d;
    }
    let field = product_field(annotation);
    if d.family() == ImageFamily::Nws {
        d.product = Some("NWS".to_owned());
    } else if let Some((product, _)) = &field {
        d.product = Some(product.clone());
    }
    for (key, value) in ancillary_pairs(headers.ancillary_text().unwrap_or("")) {
        match key {
            KEY_TIME if valid_time(value) => d.time = Some(value.to_owned()),
            KEY_CHANNEL => match value.parse::<u8>() {
                Ok(n) if (1..=16).contains(&n) => {
                    d.channel = Some(n.to_string());
                    d.channel_numeric = true;
                }
                _ => match channel_field(annotation) {
                    Some(n) => {
                        d.channel = Some(n.to_string());
                        d.channel_numeric = true;
                    }
                    None if !value.is_empty() && !is_not_applicable(value) => {
                        d.channel = Some(value.to_owned());
                    }
                    None => {}
                },
            },
            KEY_REGION => {
                let mapped = match value {
                    REGION_FULL_DISK => Some("FD"),
                    REGION_MESOSCALE => field.as_ref().and_then(|f| f.1).filter(|r| *r != "FD"),
                    _ => None,
                };
                match mapped {
                    Some(r) => {
                        d.region = Some(r.to_owned());
                        d.region_mapped = true;
                    }
                    None if !value.is_empty() => d.region = Some(value.to_owned()),
                    None => {}
                }
            }
            _ => {}
        }
    }
    d
}

// ---- Assembly. ----

/// Why an image was closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    /// Every segment arrived.
    Complete,
    /// A newer image of the same product started.
    Superseded,
    /// No segment for the timeout.
    TimedOut,
    /// The open-image limit needed its room (the least recently updated image).
    Evicted,
    /// End of the stream.
    EndOfStream,
}

impl Closed {
    /// Stable name used in the record.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::Superseded => "superseded",
            Self::TimedOut => "timeout",
            Self::Evicted => "evicted",
            Self::EndOfStream => "end-of-stream",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    Missing,
    Received,
    Filled,
}

/// Geometry shared by the segments of one image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Geometry {
    width: usize,
    height: usize,
    bits: u8,
    segments: u16,
}

/// Where one file goes in its image.
struct Placement {
    geometry: Geometry,
    /// First column and line.
    start: (usize, usize),
    /// Columns and lines of the file.
    size: (usize, usize),
    number: u16,
    /// Index of the segment (`number` from [`ImageFamily::first_segment`]).
    index: usize,
    /// Image identifier of a segment; `None` for a single-file image.
    identifier: Option<u16>,
    segment: Option<SegmentIdentification>,
}

struct OpenImage {
    key: (Option<u16>, u16),
    segmented: bool,
    geometry: Geometry,
    description: Description,
    family: ImageFamily,
    pixels: Vec<u8>,
    lines: Vec<Line>,
    received: Vec<bool>,
    /// Originating files: (segment number, file name).
    sources: Vec<(u16, String)>,
    /// Header metadata of the lowest-numbered segment received.
    headers: (u16, ProductRecord),
    first_stem: String,
    channel_apid: (u8, u16),
    recovered_files: u32,
    last_time: Option<Duration>,
    touched: u64,
}

impl OpenImage {
    fn complete_set(&self) -> bool {
        self.received.iter().all(|&r| r)
    }
}

/// The header fields an image record keeps verbatim (from one segment).
fn header_record(
    headers: &LritHeaders<'_>,
    segment: Option<&SegmentIdentification>,
) -> ProductRecord {
    let mut r = ProductRecord::new();
    r.set("lrit.file_type", &headers.primary.file_type.to_string());
    if let Some(s) = headers.image_structure() {
        r.set("lrit.compression_flag", &s.compression.to_string());
    }
    if let Some(n) = noaa_header(headers) {
        r.set("noaa.agency", n.agency);
        r.set("noaa.product_id", &n.product_id.to_string());
        r.set("noaa.product_sub_id", &n.product_sub_id.to_string());
        r.set("noaa.parameter", &n.parameter.to_string());
        r.set("noaa.compression", &n.compression.to_string());
    }
    if let Some(a) = headers.annotation() {
        r.set("annotation", a);
    }
    if let Some(t) = headers.time_stamp().as_ref().and_then(time_stamp_rfc3339) {
        r.set("transmitted", &t);
        r.set("transmitted.zone", "UTC");
    }
    if let Some(s) = segment {
        r.set(
            "lrit.segment.image_identifier",
            &s.image_identifier.to_string(),
        );
        r.set("lrit.segment.number", &s.segment_number.to_string());
        r.set("lrit.segment.start_column", &s.start_column.to_string());
        r.set("lrit.segment.start_line", &s.start_line.to_string());
    }
    if let Some(n) = headers.image_navigation() {
        r.set("lrit.navigation.projection", n.projection);
        r.set(
            "lrit.navigation.column_scaling",
            &n.column_scaling.to_string(),
        );
        r.set("lrit.navigation.line_scaling", &n.line_scaling.to_string());
        r.set(
            "lrit.navigation.column_offset",
            &n.column_offset.to_string(),
        );
        r.set("lrit.navigation.line_offset", &n.line_offset.to_string());
    }
    if let Some(a) = headers.ancillary_text() {
        r.set("lrit.ancillary", a);
    }
    if let Some(f) = headers.find(3) {
        r.set_bytes("lrit.data_function", f.payload());
    }
    r
}

/// The segment record of a relayed Himawari image with the placement its number gives
/// ([LRIT-IMG-19]): the segments are equal horizontal bands numbered from 1, so segment `n` starts at
/// line `(n - 1) × lines` whatever origin the producer counted its start line from, and an image height
/// of 0 is the height of all the bands.
fn himawari_segment(s: SegmentIdentification, size: (usize, usize)) -> SegmentIdentification {
    let bounded = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
    let index = s.segment_number.saturating_sub(FIRST_SEGMENT_HIMAWARI);
    SegmentIdentification {
        start_column: 0,
        start_line: bounded(usize::from(index) * size.1),
        max_line: if s.max_line == 0 {
            bounded(usize::from(s.max_segment) * size.1)
        } else {
            s.max_line
        },
        ..s
    }
}

/// Writes the samples of one segment (data field `data`, `columns` × `lines` samples of `bits`
/// bits, MSB first, no gaps, [LRIT-SEG-04]) into the image buffer at its position.
fn place(image: &mut OpenImage, data: &[u8], start: (usize, usize), size: (usize, usize)) {
    let (first_column, first_line) = start;
    let (columns, lines) = size;
    let g = image.geometry;
    let per = sample_octets(g.bits);
    match g.bits {
        8 | 16 => {
            let row = columns * per;
            for y in 0..lines {
                let at = ((first_line + y) * g.width + first_column) * per;
                image.pixels[at..at + row].copy_from_slice(&data[y * row..(y + 1) * row]);
            }
        }
        bits => {
            let bits = usize::from(bits);
            for y in 0..lines {
                for x in 0..columns {
                    let first = (y * columns + x) * bits;
                    let mut v: u16 = 0;
                    for k in first..first + bits {
                        let bit = (data[k / 8] >> (7 - k % 8)) & 1;
                        v = (v << 1) | u16::from(bit);
                    }
                    let at = ((first_line + y) * g.width + first_column + x) * per;
                    if per == 2 {
                        image.pixels[at..at + 2].copy_from_slice(&v.to_be_bytes());
                    } else {
                        image.pixels[at] = v.to_be_bytes()[1];
                    }
                }
            }
        }
    }
}

// ---- Incomplete images (task 256). ----

/// Whether an image that closed is delivered, for the floor of `Selection::incomplete_floor`
/// (`None` keeps every image): a complete image always is; an incomplete one is kept only when the
/// floor is below 100 and its **received** segments reach the floor. An image whose segment count
/// is unknown (a single-file image) is incomplete when it has missing or lost lines, and is then
/// discarded whatever the floor: no share is made up for it. `segments` is (received, total).
#[must_use]
pub fn keeps_image(floor: Option<u8>, complete: bool, segments: Option<(usize, usize)>) -> bool {
    let Some(floor) = floor else {
        return true;
    };
    if complete {
        return true;
    }
    if floor >= 100 {
        return false;
    }
    segments.is_some_and(|(received, total)| {
        total > 0 && received.saturating_mul(100) >= usize::from(floor).saturating_mul(total)
    })
}

/// Most discard notes held until they are read; the oldest is dropped beyond it (the counter
/// [`ImageStatus::discarded_incomplete`] still counts it).
pub const MAX_DISCARD_NOTES: usize = 32;

/// What the log says of one discarded image: what it was and how much of it arrived.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscardedImage {
    /// Satellite name from the file names, when known.
    pub satellite: Option<String>,
    /// Product name, when known.
    pub product: Option<String>,
    /// Channel, when known.
    pub channel: Option<String>,
    /// Region (`FD`, `M1`, `M2`, ...), when known.
    pub region: Option<String>,
    /// Observation time (UTC, RFC 3339), when known.
    pub time: Option<String>,
    /// Segments received, when the image is segmented.
    pub segments_received: Option<u16>,
    /// Segments of the image, when it is segmented.
    pub segments_total: Option<u16>,
    /// The floor in force, in percent.
    pub floor: u8,
}

/// The bounded hand-over of the discard notes from the data path to whoever logs them: the handler
/// never logs (the plugin has no logging dependency, and the reception does not wait on a log
/// sink); the composition root drains the notes at its sampling interval, one log line per image.
#[derive(Debug, Default)]
pub struct DiscardNotes {
    queue: Mutex<VecDeque<DiscardedImage>>,
}

impl DiscardNotes {
    /// An empty hand-over.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a note, dropping the oldest beyond [`MAX_DISCARD_NOTES`].
    pub fn push(&self, note: DiscardedImage) {
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        if queue.len() >= MAX_DISCARD_NOTES {
            queue.pop_front();
        }
        queue.push_back(note);
    }

    /// Takes every note held, oldest first.
    #[must_use]
    pub fn drain(&self) -> Vec<DiscardedImage> {
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        queue.drain(..).collect()
    }
}

// ---- Handler. ----

/// Counters of the image handler.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImageStatus {
    /// Image files given to the handler.
    pub files: u64,
    /// Segments placed into an image (a single-file image counts one).
    pub segments_received: u64,
    /// Segments not placed: duplicates, inconsistent, beyond the limits, late, unsupported.
    pub segments_discarded: u64,
    /// Segments whose number was already received for the image (the first is kept).
    pub duplicates: u64,
    /// Segments whose geometry contradicts their own headers or their image's.
    pub inconsistent: u64,
    /// Segments of an image larger than the limits: never allocated.
    pub beyond_limits: u64,
    /// Segments of an image older than the open image of the same product: their image was
    /// already closed.
    pub late: u64,
    /// Files with no usable image structure or a bit depth outside 1–16.
    pub unsupported: u64,
    /// Files whose data field is compressed with a coding that is not decoded (not Rice, not
    /// GIF): forwarded as received only.
    pub not_decoded: u64,
    /// Images delivered complete.
    pub images_complete: u64,
    /// Images delivered incomplete (fill and the list of missing parts).
    pub images_incomplete: u64,
    /// Images closed because a newer image of the same product started.
    pub superseded: u64,
    /// Images closed by the timeout.
    pub timed_out: u64,
    /// Images closed to make room under the open-image limit.
    pub evicted: u64,
    /// Images closed at the end of the stream.
    pub closed_at_end: u64,
    /// Images that could not be encoded within the unit limit: not delivered.
    pub encoding_failures: u64,
    /// Original image files forwarded unchanged.
    pub originals_forwarded: u64,
    /// Original image files not forwarded: the reception does not store them (task 255).
    pub originals_not_stored: u64,
    /// Images that arrived incomplete and were discarded by choice, not delivered (task 256): not
    /// an error and not a loss. Never counted in `images_incomplete`.
    pub discarded_incomplete: u64,
    /// Units the output refused or that could not be built.
    pub output_failures: u64,
    /// Images in assembly at the last publication.
    pub open_images: u64,
    /// Octets of sample buffers in assembly at the last publication.
    pub open_octets: u64,
    /// Largest value of `open_octets` since the start.
    pub peak_open_octets: u64,
}

impl ImageStatus {
    /// Images delivered, complete or not (the dashboard's "images received").
    #[must_use]
    pub fn images_received(&self) -> u64 {
        self.images_complete + self.images_incomplete
    }
}

/// The statistics cell of the image handler.
pub type ImageReport = Published<ImageStatus>;

/// The image product handler.
pub struct ImageHandler {
    limits: ImageLimits,
    max_open: usize,
    report: Arc<ImageReport>,
    status: ImageStatus,
    open: Vec<OpenImage>,
    sequence: u64,
    touched: u64,
    /// Whether the original files are forwarded (task 255).
    originals: bool,
    /// The floor of the share of segments of an incomplete image (task 256); `None` keeps them.
    incomplete_floor: Option<u8>,
    /// Where the discarded images are noted for the log.
    notes: Arc<DiscardNotes>,
    /// The PNG encoder thread (task 298), started at the first image to close.
    encoder: Option<Encoder>,
    /// Whether starting the thread was tried (and failed, when `encoder` is `None`).
    encoder_tried: bool,
}

impl ImageHandler {
    /// A handler publishing into `report`; `limits.max_open` 0 is resolved by
    /// [`ProductHandler::set_profile`] (the Raspberry Pi 3 value until then, the fallback profile).
    #[must_use]
    pub fn new(limits: ImageLimits, report: Arc<ImageReport>) -> Self {
        let max_open = match limits.max_open {
            0 => profile_max_open_images(ProfileId::RaspberryPi3),
            n => n,
        };
        Self {
            limits,
            max_open,
            report,
            status: ImageStatus::default(),
            open: Vec::new(),
            sequence: 0,
            touched: 0,
            originals: true,
            incomplete_floor: None,
            notes: Arc::new(DiscardNotes::new()),
            encoder: None,
            encoder_tried: false,
        }
    }

    /// The builder to register with `FileReconstructionFactory::with_handler`.
    #[must_use]
    pub fn builder(limits: ImageLimits, report: Arc<ImageReport>) -> HandlerBuilder {
        Self::builder_noting(limits, report, Arc::new(DiscardNotes::new()))
    }

    /// [`Self::builder`] whose handlers leave a note in `notes` for every image they discard
    /// (task 256).
    #[must_use]
    pub fn builder_noting(
        limits: ImageLimits,
        report: Arc<ImageReport>,
        notes: Arc<DiscardNotes>,
    ) -> HandlerBuilder {
        Arc::new(move || {
            let mut handler = Self::new(limits, Arc::clone(&report));
            handler.notes = Arc::clone(&notes);
            Box::new(handler) as Box<dyn ProductHandler>
        })
    }

    /// The hand-over where the discarded images are noted (task 256).
    #[must_use]
    pub fn notes(&self) -> &Arc<DiscardNotes> {
        &self.notes
    }

    /// The counters now.
    #[must_use]
    pub fn status(&self) -> ImageStatus {
        self.status
    }

    /// Images in assembly at once.
    #[must_use]
    pub fn max_open(&self) -> usize {
        self.max_open
    }

    fn publish(&mut self) {
        let octets: usize = self.open.iter().map(|i| i.pixels.len()).sum();
        self.status.open_images = self.open.len() as u64;
        self.status.open_octets = octets as u64;
        self.status.peak_open_octets = self.status.peak_open_octets.max(octets as u64);
        self.report.publish(&self.status);
    }

    fn discard(&mut self, counter: fn(&mut ImageStatus) -> &mut u64) {
        *counter(&mut self.status) += 1;
        self.status.segments_discarded += 1;
    }

    /// Forwards the file as it was delivered (`lrit-image`), when the reception stores the
    /// original files; otherwise counts it, without copying it.
    fn forward(&mut self, file: &ReconstructedFile, output: &mut Output) -> usize {
        if !self.originals {
            self.status.originals_not_stored += 1;
            return 0;
        }
        let content = file.content();
        let unit = FileUnit::with_bound(content.len().max(1))
            .ok()
            .and_then(|mut u| {
                u.set_name(&file.name, ORIGINAL_KIND).ok()?;
                u.extend(content).ok()?;
                u.complete = file.complete;
                u.header.sequence = self.sequence;
                Some(u)
            });
        let Some(unit) = unit else {
            self.status.output_failures += 1;
            return 0;
        };
        self.sequence += 1;
        if output.push(Unit::File(unit)).is_some() {
            self.status.output_failures += 1;
            return 0;
        }
        self.status.originals_forwarded += 1;
        1
    }

    /// Places one file into its image and closes what it completes or supersedes.
    fn take(&mut self, file: &ReconstructedFile, output: &mut Output) -> usize {
        let content = file.content();
        let Ok(headers) = LritHeaders::parse(content) else {
            self.discard(|s| &mut s.unsupported);
            return 0;
        };
        let data = content.get(headers.len()..).unwrap_or(&[]);
        let description = describe(&headers);
        if file.compressed && file.decompressed.is_none() {
            if data.starts_with(GIF_SIGNATURE) && file.complete {
                return self.deliver_gif(file, &headers, &description, data, output);
            }
            self.status.not_decoded += 1;
            return 0;
        }
        let Some(placement) = self.validate(&headers, description.family(), data) else {
            return 0;
        };
        let mut written = 0;
        let Some(index) = self.slot(&placement, description, file, output, &mut written) else {
            return written;
        };
        self.fill_in(index, &placement, file, &headers, data);
        if self.open[index].complete_set() && output.room() >= 2 {
            let done = self.open.remove(index);
            written += self.close(done, Closed::Complete, output);
        }
        written
    }

    /// The position of a file in its image, from its headers checked against the limits and
    /// against themselves; `None` (counted) for a file that cannot be placed.
    fn validate(
        &mut self,
        headers: &LritHeaders<'_>,
        family: ImageFamily,
        data: &[u8],
    ) -> Option<Placement> {
        let Some(structure) = headers.image_structure() else {
            self.discard(|s| &mut s.unsupported);
            return None;
        };
        let bits = structure.bits_per_pixel;
        if bits == 0 || bits > 16 {
            self.discard(|s| &mut s.unsupported);
            return None;
        }
        let size = (usize::from(structure.columns), usize::from(structure.lines));
        let segment = segment_identification(headers).map(|s| match family {
            ImageFamily::Himawari => himawari_segment(s, size),
            _ => s,
        });
        let geometry = segment.as_ref().map_or(
            Geometry {
                width: size.0,
                height: size.1,
                bits,
                segments: 1,
            },
            |s| Geometry {
                width: usize::from(s.max_column),
                height: usize::from(s.max_line),
                bits,
                segments: s.max_segment,
            },
        );
        let (start, number) = segment
            .as_ref()
            .map_or(((0, 0), family.first_segment()), |s| {
                (
                    (usize::from(s.start_column), usize::from(s.start_line)),
                    s.segment_number,
                )
            });
        if geometry.width == 0
            || geometry.height == 0
            || geometry.width > self.limits.max_columns
            || geometry.height > self.limits.max_lines
        {
            self.discard(|s| &mut s.beyond_limits);
            return None;
        }
        let needed = (size.0 * size.1 * usize::from(bits)).div_ceil(8);
        let index = number.checked_sub(family.first_segment()).map(usize::from);
        if size.0 == 0
            || size.1 == 0
            || index.is_none_or(|n| n >= usize::from(geometry.segments))
            || start.0 + size.0 > geometry.width
            || start.1 + size.1 > geometry.height
            || data.len() < needed
        {
            self.discard(|s| &mut s.inconsistent);
            return None;
        }
        Some(Placement {
            geometry,
            start,
            size,
            number,
            index: index.unwrap_or(0),
            identifier: segment.as_ref().map(|s| s.image_identifier),
            segment,
        })
    }

    /// The index of the open image the placement belongs to, opening it (after closing what it
    /// supersedes and what the limit evicts) when there is none; `None` (counted) for a duplicate,
    /// a contradicting or late segment, or a buffer that cannot be allocated.
    fn slot(
        &mut self,
        placement: &Placement,
        description: Description,
        file: &ReconstructedFile,
        output: &mut Output,
        written: &mut usize,
    ) -> Option<usize> {
        let key = (description.product_id, placement.identifier.unwrap_or(0));
        if let Some(i) = placement.identifier.and_then(|_| {
            // The identifier of a relayed Himawari image is that of another producer: its band
            // and time must agree too, so two bands never share an image.
            let same = |o: &OpenImage| {
                o.family != ImageFamily::Himawari
                    || (o.description.channel == description.channel
                        && o.description.time == description.time)
            };
            self.open
                .iter()
                .position(|o| o.segmented && o.key == key && same(o))
        }) {
            if self.open[i].geometry != placement.geometry {
                self.discard(|s| &mut s.inconsistent);
                return None;
            }
            if self.open[i].received[placement.index] {
                self.discard(|s| &mut s.duplicates);
                return None;
            }
            return Some(i);
        }
        if placement.identifier.is_some()
            && let Some(product) = description.product_key()
        {
            let same = |o: &OpenImage| o.description.product_key().as_ref() == Some(&product);
            // A segment of an image older than the open one of its product arrived late: its
            // image was already closed.
            if self
                .open
                .iter()
                .any(|o| same(o) && o.description.time > description.time)
            {
                self.discard(|s| &mut s.late);
                return None;
            }
            while let Some(i) = self.open.iter().position(same) {
                let old = self.open.remove(i);
                *written += self.close(old, Closed::Superseded, output);
            }
        }
        while self.open.len() >= self.max_open {
            let Some(i) = self
                .open
                .iter()
                .enumerate()
                .min_by_key(|(_, o)| o.touched)
                .map(|(i, _)| i)
            else {
                break;
            };
            let old = self.open.remove(i);
            *written += self.close(old, Closed::Evicted, output);
        }
        let g = placement.geometry;
        let octets = g.width * g.height * sample_octets(g.bits);
        let mut pixels = Vec::new();
        if pixels.try_reserve_exact(octets).is_err() {
            self.discard(|s| &mut s.beyond_limits);
            return None;
        }
        pixels.resize(octets, FILL_VALUE);
        let family = description.family();
        self.open.push(OpenImage {
            key,
            segmented: placement.identifier.is_some(),
            geometry: g,
            description,
            family,
            pixels,
            lines: vec![Line::Missing; g.height],
            received: vec![false; usize::from(g.segments)],
            sources: Vec::new(),
            headers: (u16::MAX, ProductRecord::new()),
            first_stem: stem(file),
            channel_apid: (file.channel, file.apid),
            recovered_files: 0,
            last_time: None,
            touched: 0,
        });
        Some(self.open.len() - 1)
    }

    /// Writes a validated file into the open image `index` and records what it brought.
    fn fill_in(
        &mut self,
        index: usize,
        p: &Placement,
        file: &ReconstructedFile,
        headers: &LritHeaders<'_>,
        data: &[u8],
    ) {
        self.touched += 1;
        let image = &mut self.open[index];
        place(image, data, p.start, p.size);
        for line in &mut image.lines[p.start.1..p.start.1 + p.size.1] {
            *line = Line::Received;
        }
        // Lines that are fill of a recovered file (octet ranges of the content).
        if !file.filled.is_empty() {
            image.recovered_files += 1;
            let line_bits = p.size.0 * usize::from(p.geometry.bits);
            for range in &file.filled {
                let from = range.start.saturating_sub(headers.len()) * 8 / line_bits;
                let to = (range.end.saturating_sub(headers.len()) * 8).div_ceil(line_bits);
                for y in from..to.min(p.size.1) {
                    image.lines[p.start.1 + y] = Line::Filled;
                }
            }
        } else if !file.complete {
            image.recovered_files += 1;
        }
        image.received[p.index] = true;
        let at = image.sources.partition_point(|(n, _)| *n < p.number);
        image.sources.insert(at, (p.number, file.name.clone()));
        if p.number < image.headers.0 {
            image.headers = (p.number, header_record(headers, p.segment.as_ref()));
        }
        image.last_time = file.last_time.or(image.last_time);
        image.touched = self.touched;
        self.status.segments_received += 1;
    }

    /// An NWS image whose data field is a GIF file: delivered as received.
    fn deliver_gif(
        &mut self,
        file: &ReconstructedFile,
        headers: &LritHeaders<'_>,
        description: &Description,
        data: &[u8],
        output: &mut Output,
    ) -> usize {
        let mut record = image_record(description, "gif");
        if let Some(s) = headers.image_structure() {
            record.set("image.columns", &s.columns.to_string());
            record.set("image.lines", &s.lines.to_string());
            record.set("image.bits_per_pixel", &s.bits_per_pixel.to_string());
        }
        record.set("image.closed", Closed::Complete.name());
        record.set("image.sources", &file.name);
        record.set("source.channel", &file.channel.to_string());
        record.set("source.apid", &file.apid.to_string());
        if let Some(t) = file.last_time {
            record.set("received.stream_s", &format!("{:.3}", t.as_secs_f64()));
        }
        record.extend(header_record(headers, None));
        let product = Product::build(
            format!("{}.gif", stem(file)),
            description.family().unit_kind().to_owned(),
            data.to_vec(),
            ProductStatus::Complete,
            None,
            record,
        );
        self.status.segments_received += 1;
        self.deliver(&product, output)
    }

    /// Closes an image: encodes it, delivers it with its record, counts it.
    fn close(&mut self, mut image: OpenImage, reason: Closed, output: &mut Output) -> usize {
        match reason {
            Closed::Complete => {}
            Closed::Superseded => self.status.superseded += 1,
            Closed::TimedOut => self.status.timed_out += 1,
            Closed::Evicted => self.status.evicted += 1,
            Closed::EndOfStream => self.status.closed_at_end += 1,
        }
        if self.discards(&image) {
            return 0;
        }
        let g = image.geometry;
        let (record, status, reason) = closed_record(&image, reason);
        let name = format!(
            "{}.png",
            image.description.name().unwrap_or(image.first_stem)
        );
        let job = Job {
            // The samples move to the encoder: no copy, and freed once encoded.
            pixels: std::mem::take(&mut image.pixels),
            width: g.width,
            height: g.height,
            bits: g.bits,
            max_octets: self.limits.max_encoded_octets,
            meta: Meta {
                name,
                kind: image.family.unit_kind().to_owned(),
                status,
                reason,
                record,
            },
        };
        match self.submit(job) {
            Ok(()) => 0,
            // No thread, or its queue is full: encoded here, as before task 298.
            Err(job) => self.finish(job.run(), output),
        }
    }

    /// Queues `job` for the encoder thread (started on first use).
    fn submit(&mut self, job: Job) -> Result<(), Box<Job>> {
        if self.encoder.is_none() && !self.encoder_tried {
            self.encoder_tried = true;
            self.encoder = Encoder::start();
        }
        match self.encoder.as_mut() {
            Some(encoder) => encoder.submit(job),
            None => Err(Box::new(job)),
        }
    }

    /// Builds the product of an encoded image and delivers it.
    fn finish(&mut self, done: Done, output: &mut Output) -> usize {
        let Ok(bytes) = done.bytes else {
            self.status.encoding_failures += 1;
            return 0;
        };
        let m = done.meta;
        let product = Product::build(m.name, m.kind, bytes, m.status, m.reason, m.record);
        self.deliver(&product, output)
    }

    /// Waits for every image still encoding and delivers it, as far as `output` has room
    /// (tests, which look at the output right after a call; the pipeline never waits).
    #[cfg(feature = "test-support")]
    pub fn settle(&mut self, output: &mut Output) -> usize {
        let mut written = 0;
        while output.room() >= 2 {
            let Some(done) = self.encoder.as_mut().and_then(Encoder::wait) else {
                break;
            };
            written += self.finish(done, output);
        }
        self.publish();
        written
    }

    /// Delivers one finished image if the output has room for it; returns the units written.
    fn deliver_encoded(&mut self, output: &mut Output) -> usize {
        if output.room() < 2 {
            return 0;
        }
        let Some(done) = self.encoder.as_mut().and_then(Encoder::try_take) else {
            return 0;
        };
        self.finish(done, output)
    }

    /// Whether the image that closed is discarded by choice (task 256): counted, noted for the
    /// log and not delivered, so nothing is written, indexed or rendered for it. Decided from the
    /// accounting the assembly already keeps, before the image is encoded.
    fn discards(&mut self, image: &OpenImage) -> bool {
        let Some(floor) = self.incomplete_floor else {
            return false;
        };
        let received = image.received.iter().filter(|&&r| r).count();
        let complete = received == image.received.len()
            && image.lines.iter().all(|&line| line == Line::Received);
        let segments = image
            .segmented
            .then_some((received, usize::from(image.geometry.segments)));
        if keeps_image(Some(floor), complete, segments) {
            return false;
        }
        self.status.discarded_incomplete += 1;
        self.notes.push(DiscardedImage {
            satellite: image.description.satellite.clone(),
            product: image.description.product.clone(),
            channel: image.description.channel.clone(),
            region: image.description.region.clone(),
            time: image.description.time.clone(),
            segments_received: segments.and_then(|(r, _)| u16::try_from(r).ok()),
            segments_total: segments.map(|_| image.geometry.segments),
            floor,
        });
        true
    }

    /// Pushes a product and its record, counting it.
    fn deliver(&mut self, product: &Product, output: &mut Output) -> usize {
        let n = push_product(product, output, &mut self.sequence);
        if n < 2 {
            self.status.output_failures += 1;
            return n;
        }
        if product.status == ProductStatus::Complete {
            self.status.images_complete += 1;
        } else {
            self.status.images_incomplete += 1;
        }
        n
    }

    /// The open image to close now, if any: a complete one first, then one past the timeout.
    fn due(&self, now: Option<Duration>) -> Option<(usize, Closed)> {
        if let Some(i) = self.open.iter().position(OpenImage::complete_set) {
            return Some((i, Closed::Complete));
        }
        let now = now?;
        self.open
            .iter()
            .position(|o| {
                o.last_time
                    .is_some_and(|t| now.saturating_sub(t) > self.limits.timeout)
            })
            .map(|i| (i, Closed::TimedOut))
    }
}

/// `a-b,c,…` ranges of the line indices (from 0) where `pick` holds, at most [`MAX_RANGES`] (the
/// rest summarized), and how many lines.
fn ranges(lines: &[Line], pick: impl Fn(Line) -> bool) -> (String, usize) {
    let mut parts = Vec::new();
    let mut count = 0;
    let mut extra = 0;
    let mut y = 0;
    while y < lines.len() {
        if !pick(lines[y]) {
            y += 1;
            continue;
        }
        let from = y;
        while y < lines.len() && pick(lines[y]) {
            y += 1;
        }
        count += y - from;
        if parts.len() < MAX_RANGES {
            parts.push(if y - from == 1 {
                from.to_string()
            } else {
                format!("{from}-{}", y - 1)
            });
        } else {
            extra += 1;
        }
    }
    if extra > 0 {
        parts.push(format!("+{extra}-more-ranges"));
    }
    (parts.join(","), count)
}

/// The record of a closed image, its status and the reason when incomplete.
fn closed_record(
    image: &OpenImage,
    reason: Closed,
) -> (ProductRecord, ProductStatus, Option<&'static str>) {
    let g = image.geometry;
    let mut record = image_record(&image.description, "png");
    record.set("image.columns", &g.width.to_string());
    record.set("image.lines", &g.height.to_string());
    record.set("image.bits_per_pixel", &g.bits.to_string());
    record.set(
        "image.png_bit_depth",
        &png_depth(g.bits).unwrap_or(g.bits).to_string(),
    );
    record.set("image.fill_value", &FILL_VALUE.to_string());
    record.set("image.closed", reason.name());
    if image.segmented {
        record.set("image.segments", &g.segments.to_string());
        record.set(
            "image.segments_received",
            &image.received.iter().filter(|&&r| r).count().to_string(),
        );
    }
    let missing_segments: Vec<String> = image
        .received
        .iter()
        .enumerate()
        .filter(|(_, r)| !**r)
        .map(|(n, _)| (n + usize::from(image.family.first_segment())).to_string())
        .collect();
    if !missing_segments.is_empty() {
        record.set("image.missing_segments", &missing_segments.join(","));
    }
    let (missing, missing_count) = ranges(&image.lines, |l| l == Line::Missing);
    if !missing.is_empty() {
        record.set("image.missing_lines", &missing);
        record.set("image.missing_line_count", &missing_count.to_string());
    }
    let (filled, filled_count) = ranges(&image.lines, |l| l == Line::Filled);
    if !filled.is_empty() {
        record.set("image.filled_lines", &filled);
        record.set("image.filled_line_count", &filled_count.to_string());
    }
    if image.recovered_files > 0 {
        record.set("image.recovered_files", &image.recovered_files.to_string());
    }
    let names: Vec<&str> = image.sources.iter().map(|(_, n)| n.as_str()).collect();
    record.set("image.sources", &names.join(","));
    record.set("source.channel", &image.channel_apid.0.to_string());
    record.set("source.apid", &image.channel_apid.1.to_string());
    if let Some(t) = image.last_time {
        record.set("received.stream_s", &format!("{:.3}", t.as_secs_f64()));
    }
    if image.headers.0 != u16::MAX {
        record.set("lrit.headers_from_segment", &image.headers.0.to_string());
    }
    record.extend(image.headers.1.clone());
    let complete = missing_segments.is_empty() && missing_count == 0 && filled_count == 0;
    let (status, reason_text) = if complete {
        (ProductStatus::Complete, None)
    } else if !missing_segments.is_empty() {
        (ProductStatus::Incomplete, Some("segments missing; filled"))
    } else if missing_count > 0 {
        (ProductStatus::Incomplete, Some("lines missing; filled"))
    } else {
        (
            ProductStatus::Incomplete,
            Some("lines lost in transmission; filled"),
        )
    };
    (record, status, reason_text)
}

/// The organization keys of an image (`docs/requirements/image-manager.md`).
fn image_record(d: &Description, format: &str) -> ProductRecord {
    let mut r = ProductRecord::new();
    if let Some(s) = &d.satellite {
        r.set("image.satellite", s);
    } else if d.family() == ImageFamily::Other {
        // A relay the plugin does not know: said, so that nobody takes it for the satellite received.
        r.set("image.origin", "not-identified");
    }
    if let Some(p) = &d.product {
        r.set("image.product", p);
    }
    if let Some(region) = &d.region {
        r.set("image.region", region);
    }
    if let Some(c) = &d.channel {
        r.set("image.channel", c);
    }
    if let Some(t) = &d.time {
        r.set("image.time_utc", t);
        r.set("image.date", &t[..10]);
        r.set("image.time", &t[11..t.len() - 1]);
    }
    r.set("image.format", format);
    r
}

impl ProductHandler for ImageHandler {
    fn kind(&self) -> ProductKind {
        ProductKind::Image
    }

    fn max_outputs(&self) -> usize {
        // The original file, then up to three images with their records: those it supersedes or
        // evicts (one each at most: a new image opens only one slot and supersedes the one image of
        // its product) and its own.
        1 + 2 * 3 + 2
    }

    fn max_unit(&self) -> usize {
        self.limits.max_encoded_octets.min(MAX_FILE_UNIT_BOUND)
    }

    fn set_profile(&mut self, profile: ProfileId) {
        if self.limits.max_open == 0 {
            self.max_open = profile_max_open_images(profile);
        }
    }

    fn set_selection(&mut self, selection: Selection) {
        self.originals = selection.keeps(StoredKind::OriginalImages);
        self.incomplete_floor = selection.incomplete_floor();
    }

    fn handle(&mut self, file: &ReconstructedFile, output: &mut Output) -> usize {
        self.status.files += 1;
        let mut written = self.forward(file, output);
        written += self.take(file, output);
        written += self.deliver_encoded(output);
        self.publish();
        written
    }

    fn tick(&mut self, now: Duration, output: &mut Output) -> usize {
        let mut written = self.deliver_encoded(output);
        let due = if output.room() >= 2 {
            self.due(Some(now))
        } else {
            None
        };
        if let Some((i, reason)) = due {
            let image = self.open.remove(i);
            written += self.close(image, reason, output);
        }
        self.publish();
        written
    }

    fn flush(&mut self, output: &mut Output) -> usize {
        let mut written = 0;
        while output.room() >= 2 && !self.open.is_empty() {
            let (i, reason) = self.due(None).unwrap_or_else(|| {
                let oldest = self
                    .open
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, o)| o.touched)
                    .map_or(0, |(i, _)| i);
                (oldest, Closed::EndOfStream)
            });
            let image = self.open.remove(i);
            written += self.close(image, reason, output);
        }
        // The images still encoding: waited for, as far as the output has room.
        while output.room() >= 2 {
            let Some(done) = self.encoder.as_mut().and_then(Encoder::wait) else {
                break;
            };
            written += self.finish(done, output);
        }
        self.publish();
        written
    }

    fn pending(&self) -> bool {
        !self.open.is_empty() || self.encoder.as_ref().is_some_and(|e| e.in_flight() > 0)
    }

    fn images_received(&self) -> Option<u64> {
        Some(self.status.images_received())
    }

    fn reset(&mut self) {
        self.open.clear();
        // The thread ends with its queue; images still encoding are dropped with it.
        self.encoder = None;
        self.encoder_tried = false;
        self.status = ImageStatus::default();
        self.sequence = 0;
        self.touched = 0;
        self.report.publish(&self.status);
    }
}
