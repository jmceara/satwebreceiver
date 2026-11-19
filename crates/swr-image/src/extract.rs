// SPDX-License-Identifier: GPL-3.0-or-later

//! Attribute extraction (task 088): the eight attributes of the index and the dimensions, from
//! the stored reference of a product, its metadata record and the first octets of the file.
//!
//! The names the attributes take (channel, region, product type) come from what the producing
//! plugin wrote into the record; nothing satellite-specific is known here. The satellite is the one
//! the record names for the image (`image.satellite`), else the satellite profile of the reception
//! that stored it. An attribute the
//! product does not carry is **unknown** (`None`), never guessed.

use std::time::SystemTime;

use swr_storage::files::FileReference;
use swr_storage::index::{IndexEntry, Media, ReceptionStatus};

/// First line of every record, `format=<this>`.
pub const RECORD_FORMAT: &str = "swr-product-record/1";
/// Largest record the index reads, in octets.
pub const MAX_RECORD_BYTES: u64 = 64 * 1024;
/// Octets of the file the extraction looks at: the PNG signature and the start of its header chunk
/// (length, type, width, height, bit depth).
pub const HEAD_BYTES: usize = 25;
/// Most characters of a text attribute: longer values are cut, not refused.
const MAX_ATTRIBUTE_CHARS: usize = 64;
/// Largest dimension taken as real, in pixels.
const MAX_DIMENSION: u32 = 1 << 20;

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// The `key=value` lines of a product record, values unescaped.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Record {
    fields: Vec<(String, String)>,
}

impl Record {
    /// Reads a record. `None` when the text is not a record of the version this code knows (the
    /// first line must be `format=swr-product-record/1`); a line that is not `key=value` is
    /// skipped.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let (key, value) = lines.next()?.split_once('=')?;
        if key != "format" || value != RECORD_FORMAT {
            return None;
        }
        let fields = lines
            .filter_map(|line| {
                let (key, value) = line.split_once('=')?;
                (!key.is_empty()).then(|| (key.to_owned(), unescape(value)))
            })
            .collect();
        Some(Self { fields })
    }

    /// Every field, in the order the record has them (the name and the unescaped value).
    #[must_use]
    pub fn fields(&self) -> &[(String, String)] {
        &self.fields
    }

    /// The value of the first field named `key`.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

/// Undoes the escaping of a record value: `\\` and `\xHH`.
fn unescape(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            if bytes.get(i + 1) == Some(&b'\\') {
                out.push(b'\\');
                i += 2;
                continue;
            }
            if bytes.get(i + 1) == Some(&b'x')
                && let Some(hex) = value.get(i + 2..i + 4)
                && let Ok(byte) = u8::from_str_radix(hex, 16)
            {
                out.push(byte);
                i += 4;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A text attribute: trimmed, without control characters, cut to its limit; `None` when nothing
/// is left.
fn attribute(value: Option<&str>) -> Option<String> {
    let cleaned: String = value?
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_ATTRIBUTE_CHARS)
        .collect();
    (!cleaned.is_empty()).then_some(cleaned)
}

/// `N/A`, which a producer writes for a pair that does not apply: the Level 2+ products of the
/// GOES-R broadcast have `Channel = N/A` (task 242). It is not a channel; records stored before the
/// plugin stopped writing it are read the same way, so a re-indexing corrects them.
fn is_not_applicable(value: &str) -> bool {
    value.eq_ignore_ascii_case("N/A") || value.eq_ignore_ascii_case("NA")
}

/// The satellite the image is of, when the record says so (`image.satellite`), written as the
/// identifier of a satellite profile (`GOES-18` is `goes-18`). It is not the satellite of the
/// reception: the GOES-19 broadcast relays the imagery of other satellites, and an image of GOES-18
/// received through a GOES-19 reception is a GOES-18 image (task 243).
fn image_satellite(record: Option<&Record>) -> Option<String> {
    attribute(record?.get("image.satellite")).map(|s| s.to_ascii_lowercase())
}

/// The width, height and bit depth of a PNG whose first octets are `head`.
#[must_use]
pub fn png_header(head: &[u8]) -> Option<(u32, u32, u32)> {
    if head.len() < HEAD_BYTES || head[..8] != PNG_SIGNATURE || &head[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([head[16], head[17], head[18], head[19]]);
    let height = u32::from_be_bytes([head[20], head[21], head[22], head[23]]);
    ((1..=MAX_DIMENSION).contains(&width) && (1..=MAX_DIMENSION).contains(&height))
        .then_some((width, height, u32::from(head[24])))
}

fn dimension(record: Option<&Record>, key: &str) -> Option<u32> {
    record?
        .get(key)?
        .parse::<u32>()
        .ok()
        .filter(|n| (1..=MAX_DIMENSION).contains(n))
}

/// The reception status a record states.
#[must_use]
pub fn status_of(record: Option<&Record>) -> ReceptionStatus {
    match record.and_then(|r| r.get("status")) {
        Some("complete") => ReceptionStatus::Complete,
        // A member that could not be taken out of its container is delivered as the container:
        // part of what was announced is missing.
        Some("incomplete" | "not-extracted") => ReceptionStatus::Incomplete,
        Some("in-progress" | "in_progress") => ReceptionStatus::InProgress,
        _ => ReceptionStatus::Unknown,
    }
}

/// The extension of a path, lowercase, when it is short and plain.
fn extension(path: &str) -> Option<String> {
    let name = path.rsplit('/').next()?;
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty()
        && (1..=8).contains(&ext.len())
        && ext.bytes().all(|b| b.is_ascii_alphanumeric()))
    .then(|| ext.to_ascii_lowercase())
}

/// The index row of a product: `reference` is its stored file, `record` its metadata record when
/// it has one, `head` the first octets of the file (shorter when the file is), `now` the time of
/// indexing.
#[must_use]
pub fn extract(
    reference: &FileReference,
    record: Option<&Record>,
    head: &[u8],
    now: SystemTime,
) -> IndexEntry {
    let png = png_header(head);
    // A compacted original (task 223) is WebP: the record still describes the PNG that was
    // received, and the pixels are the same, so its size and bit depth stay those of the record.
    let webp = crate::compaction::is_webp(head);
    let webp_size = crate::compaction::webp_dimensions(head);
    let image = png.is_some() || webp || record.is_some_and(|r| r.get("image.format").is_some());
    let get = |key: &str| attribute(record.and_then(|r| r.get(key)));
    IndexEntry {
        id: reference.id(),
        satellite: image_satellite(record)
            .or_else(|| attribute(reference.satellite.as_deref())),
        channel: get("image.channel").filter(|c| !is_not_applicable(c)),
        region: get("image.region"),
        product_type: reference.product_type.clone(),
        format: if webp {
            Some("webp".to_owned())
        } else {
            get("image.format")
                .map(|f| f.to_ascii_lowercase())
                .or_else(|| png.map(|_| "png".to_owned()))
                .or_else(|| extension(&reference.path))
        },
        status: status_of(record),
        media: if image { Media::Image } else { Media::Other },
        product_time: reference.product_time,
        time_from_reception: reference.time_from_reception,
        width: png
            .map(|p| p.0)
            .or_else(|| webp_size.map(|d| d.0))
            .or_else(|| dimension(record, "image.columns")),
        height: png
            .map(|p| p.1)
            .or_else(|| webp_size.map(|d| d.1))
            .or_else(|| dimension(record, "image.lines")),
        bit_depth: png
            .map(|p| p.2)
            .or_else(|| dimension(record, "image.png_bit_depth")),
        reception: attribute(reference.reception.as_deref()),
        indexed_at: now,
        rule: None,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use swr_storage::Area;

    use super::*;

    fn reference(path: &str) -> FileReference {
        FileReference {
            area: Area::Products,
            path: path.to_owned(),
            size: 10,
            checksum: "00".repeat(32),
            layout_version: 1,
            satellite: Some("goes-19".to_owned()),
            plugin: "goes-hrit".to_owned(),
            product_type: "image-abi".to_owned(),
            product_time: SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000),
            time_from_reception: false,
            stored_at: SystemTime::UNIX_EPOCH,
            reception: Some("goes19-hrit".to_owned()),
            parent_id: None,
        }
    }

    fn png_head(width: u32, height: u32, depth: u8) -> Vec<u8> {
        let mut head = PNG_SIGNATURE.to_vec();
        head.extend_from_slice(&13_u32.to_be_bytes());
        head.extend_from_slice(b"IHDR");
        head.extend_from_slice(&width.to_be_bytes());
        head.extend_from_slice(&height.to_be_bytes());
        head.push(depth);
        head
    }

    const RECORD: &str = "format=swr-product-record/1\nproduct=a.png\ntype=image-abi\n\
        status=incomplete\nimage.satellite=GOES-19\nimage.channel=C13\nimage.region=Full Disk\n\
        image.format=png\nimage.columns=5424\nimage.lines=5424\nimage.png_bit_depth=16\n";

    #[test]
    fn a_record_gives_the_eight_attributes() {
        let record = Record::parse(RECORD).unwrap();
        let entry = extract(
            &reference("goes-19/2023/11/14/image-abi/a.png"),
            Some(&record),
            &png_head(5424, 5424, 16),
            SystemTime::UNIX_EPOCH,
        );
        assert_eq!(entry.satellite.as_deref(), Some("goes-19"));
        assert_eq!(entry.channel.as_deref(), Some("C13"));
        assert_eq!(entry.region.as_deref(), Some("Full Disk"));
        assert_eq!(entry.product_type, "image-abi");
        assert_eq!(entry.format.as_deref(), Some("png"));
        assert_eq!(entry.status, ReceptionStatus::Incomplete);
        assert_eq!(entry.media, Media::Image);
        assert!(!entry.time_from_reception);
        assert_eq!(
            (entry.width, entry.height, entry.bit_depth),
            (Some(5424), Some(5424), Some(16))
        );
    }

    /// Task 242: a Level 2+ product stored with `image.channel=N/A` has no channel in the index.
    #[test]
    fn a_not_applicable_channel_is_no_channel() {
        let text = RECORD.replace("image.channel=C13", "image.channel=N/A");
        let record = Record::parse(&text).unwrap();
        let entry = extract(
            &reference("goes-19/2023/11/14/image-abi/a.png"),
            Some(&record),
            &png_head(5424, 5424, 8),
            SystemTime::UNIX_EPOCH,
        );
        assert_eq!(entry.channel, None);
        assert_eq!(entry.region.as_deref(), Some("Full Disk"));
    }

    /// Task 243: the satellite of an image is the one the record names, not the satellite of the
    /// reception profile that stored the file (a GOES-18 image relayed through a GOES-19 reception).
    #[test]
    fn the_satellite_of_the_image_wins_over_the_satellite_of_the_reception() {
        let text = RECORD.replace("image.satellite=GOES-19", "image.satellite=GOES-18");
        let record = Record::parse(&text).unwrap();
        let received_by = reference("goes-19/2023/11/14/image-abi/a.png");
        assert_eq!(received_by.satellite.as_deref(), Some("goes-19"));
        let entry = extract(
            &received_by,
            Some(&record),
            &png_head(2712, 2712, 8),
            SystemTime::UNIX_EPOCH,
        );
        assert_eq!(entry.satellite.as_deref(), Some("goes-18"));
        // With no satellite in the record, the satellite of the reception is the only one known.
        let bare = Record::parse(&RECORD.replace("image.satellite=GOES-19
", "")).unwrap();
        let entry = extract(&received_by, Some(&bare), &png_head(1, 1, 8), SystemTime::UNIX_EPOCH);
        assert_eq!(entry.satellite.as_deref(), Some("goes-19"));
    }

    #[test]
    fn what_the_product_does_not_carry_is_unknown() {
        let mut other = reference("goes-19/2023/11/14/emwin-text/a.txt");
        other.satellite = None;
        other.product_type = "emwin-text".to_owned();
        other.reception = None;
        let entry = extract(&other, None, b"hello", SystemTime::UNIX_EPOCH);
        assert_eq!(entry.satellite, None);
        assert_eq!(entry.channel, None);
        assert_eq!(entry.region, None);
        assert_eq!(entry.format.as_deref(), Some("txt"));
        assert_eq!(entry.status, ReceptionStatus::Unknown);
        assert_eq!(entry.media, Media::Other);
        assert_eq!((entry.width, entry.height, entry.bit_depth), (None, None, None));
        assert_eq!(entry.reception, None);
    }

    #[test]
    fn the_png_header_wins_over_the_record_and_a_bad_header_is_ignored() {
        let record = Record::parse(RECORD).unwrap();
        let entry = extract(
            &reference("a/b/c/d/e.png"),
            Some(&record),
            &png_head(10, 20, 8),
            SystemTime::UNIX_EPOCH,
        );
        assert_eq!((entry.width, entry.height, entry.bit_depth), (Some(10), Some(20), Some(8)));
        assert_eq!(png_header(&png_head(0, 20, 8)), None);
        assert_eq!(png_header(b"not a png at all, not at all, not at"), None);
        assert_eq!(png_header(&png_head(1, 1, 8)[..20]), None);
    }

    #[test]
    fn a_record_of_another_version_or_without_a_format_line_is_refused() {
        assert!(Record::parse("format=swr-product-record/2\nx=y\n").is_none());
        assert!(Record::parse("x=y\n").is_none());
        assert!(Record::parse("").is_none());
        assert!(Record::parse("format=swr-product-record/1\n").is_some());
    }

    #[test]
    fn values_are_unescaped_and_bounded() {
        let record = Record::parse(
            "format=swr-product-record/1\nimage.channel=C\\x31\\\\3\nimage.region=\\xFF\\x07ok\n",
        )
        .unwrap();
        assert_eq!(record.get("image.channel"), Some("C1\\3"));
        let entry = extract(
            &reference("a/b/c/d/e.bin"),
            Some(&record),
            &[],
            SystemTime::UNIX_EPOCH,
        );
        // A control character is dropped, an invalid octet becomes the replacement character.
        assert_eq!(entry.region.as_deref(), Some("\u{FFFD}ok"));
        let long = format!("format=swr-product-record/1\nimage.channel={}\n", "x".repeat(500));
        let entry = extract(
            &reference("a/b/c/d/e.bin"),
            Record::parse(&long).as_ref(),
            &[],
            SystemTime::UNIX_EPOCH,
        );
        assert_eq!(entry.channel.map(|c| c.chars().count()), Some(MAX_ATTRIBUTE_CHARS));
    }

    #[test]
    fn the_status_names_of_the_record_map_to_the_three_values() {
        for (text, expected) in [
            ("complete", ReceptionStatus::Complete),
            ("incomplete", ReceptionStatus::Incomplete),
            ("not-extracted", ReceptionStatus::Incomplete),
            ("in-progress", ReceptionStatus::InProgress),
            ("surprise", ReceptionStatus::Unknown),
        ] {
            let record = Record::parse(&format!("format={RECORD_FORMAT}\nstatus={text}\n"));
            assert_eq!(status_of(record.as_ref()), expected, "{text}");
        }
        assert_eq!(status_of(None), ReceptionStatus::Unknown);
    }
}
