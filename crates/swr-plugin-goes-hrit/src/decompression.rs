// SPDX-License-Identifier: GPL-3.0-or-later

//! Rice decompression of GOES-R HRIT image files (task 202): the parameters from the headers
//! (`docs/protocols/lrit.md`, Compression), the per-packet decoding with
//! [`swr_decoder::rice`], the decompressed copy of the file with the primary header's data field
//! length corrected (LRIT-FILE-04), and the recovery of incomplete compressed images: missing
//! packets, and packets that do not decompress, become `scan_lines_per_packet` lines of fill each.
//!
//! Each constant cites its row of `docs/protocols/lrit.md` (row id in brackets).

use std::ops::Range;

use swr_decoder::lrit::LritHeaders;
use swr_decoder::rice::{RiceDecoder, RiceParameters};
use swr_decoder::transport::AssembledFile;

use crate::lrit::{FILE_TYPE_IMAGE, FILL_OCTET, noaa_header, rice_compression};

/// [LRIT-CMP-06] `flags` of the Rice record when it is absent: 49. Confirmed (S2).
pub const DEFAULT_FLAGS: u16 = 49;
/// [LRIT-CMP-06] `pixels_per_block` when the record is absent: 16. Confirmed (S2).
pub const DEFAULT_PIXELS_PER_BLOCK: u8 = 16;
/// [LRIT-CMP-06] `scan_lines_per_packet` when the record is absent: 1. Confirmed (S2).
pub const DEFAULT_SCAN_LINES_PER_PACKET: u8 = 1;
/// [O11] `flags` bit of the preprocessor (unit-delay predictor; szip `NN`): 32. Implementation
/// only (S4, libaec's szip mapping), confirmed bit-exact on the reference images of task 200.
pub const FLAG_PREPROCESS: u16 = 32;
/// [O11] `flags` bit of most-significant-octet-first samples (szip `MSB`): 16. Implementation
/// only (S4); irrelevant to 8-bit pixels.
pub const FLAG_MSB: u16 = 16;
/// [LRIT-CMP-07] NOAA-specific compression value of Rice: 1. Observed on every compressed image of
/// the reference data of task 200.
pub const NOAA_COMPRESSION_RICE: u8 = 1;

/// How one file is to be decompressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RiceSetup {
    /// Decoder parameters (one line = the image structure's columns).
    pub parameters: RiceParameters,
    /// Lines per packet.
    pub lines_per_packet: usize,
    /// Lines of the image structure.
    pub lines: usize,
}

impl RiceSetup {
    /// Octets of the decompressed data field the image structure declares.
    #[must_use]
    pub fn data_octets(&self) -> usize {
        self.lines * self.parameters.octets_per_line()
    }
}

/// Whether and how the data field of a file is decompressed.
#[derive(Debug, PartialEq, Eq)]
pub enum Compression {
    /// Not compressed.
    None,
    /// Rice-compressed with these parameters.
    Rice(RiceSetup),
    /// Compressed, but not decompressed here (the reason).
    Unsupported(&'static str),
}

/// The compression of a file from its headers (LRIT-FILE-06, LRIT-CMP-01–03): a compressed image
/// (compression flag ≠ 0, or a Rice record) is Rice-coded when it carries the Rice record, or when
/// its NOAA header names Rice (or is absent), with the record's parameters or their defaults.
/// Supported: file type 0, 1–16 bits per pixel, 8/16/32/64 pixels per block, at least one column,
/// line and line per packet, and a decompressed file of at most `max_octets`.
#[must_use]
pub fn compression(headers: &LritHeaders<'_>, max_octets: usize) -> Compression {
    let structure = headers.image_structure();
    let record = rice_compression(headers);
    let flagged = structure.is_some_and(|s| s.compression != 0);
    if !flagged && headers.find(crate::lrit::RECORD_RICE).is_none() {
        return Compression::None;
    }
    let Some(structure) = structure else {
        return Compression::Unsupported("no image structure");
    };
    if headers.primary.file_type != FILE_TYPE_IMAGE {
        return Compression::Unsupported("not an image file");
    }
    let noaa = noaa_header(headers).map(|n| n.compression);
    if record.is_none() && noaa.is_some_and(|c| c != NOAA_COMPRESSION_RICE) {
        return Compression::Unsupported("not Rice-compressed");
    }
    let (flags, block, per_packet) = record.map_or(
        (
            DEFAULT_FLAGS,
            DEFAULT_PIXELS_PER_BLOCK,
            DEFAULT_SCAN_LINES_PER_PACKET,
        ),
        |r| (r.flags, r.pixels_per_block, r.scan_lines_per_packet),
    );
    let parameters = RiceParameters {
        bits_per_sample: structure.bits_per_pixel,
        block_size: usize::from(block),
        samples_per_line: usize::from(structure.columns),
        preprocess: flags & FLAG_PREPROCESS != 0,
        msb_first: flags & FLAG_MSB != 0,
    };
    if parameters.validate().is_err() || structure.lines == 0 || per_packet == 0 {
        return Compression::Unsupported("Rice parameters out of range");
    }
    let setup = RiceSetup {
        parameters,
        lines_per_packet: usize::from(per_packet),
        lines: usize::from(structure.lines),
    };
    if headers.len().saturating_add(setup.data_octets()) > max_octets {
        return Compression::Unsupported("decompressed size beyond the file maximum");
    }
    Compression::Rice(setup)
}

/// A decompressed file.
#[derive(Debug, PartialEq, Eq)]
pub struct Decompressed {
    /// The header records (primary header's data field length corrected) and the decompressed
    /// data field.
    pub file: Vec<u8>,
    /// Octet ranges of `file` that are fill.
    pub filled: Vec<Range<usize>>,
    /// Packets that did not decompress.
    pub failures: u64,
}

/// What became of a compressed file.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Decompressed, complete or recovered.
    Done(Decompressed),
    /// Not delivered (the reason) after `failures` packets did not decompress.
    Discarded {
        /// Why.
        reason: &'static str,
        /// Packets that did not decompress.
        failures: u64,
    },
}

/// A hole: where fill goes (lines of decoded data before it) and its lines, when known.
type Hole = (usize, Option<usize>);

/// Decompresses `file` packet by packet (LRIT-CMP-02): each packet's data after the headers
/// decodes independently into `min(lines_per_packet, lines left)` lines. A packet that does not
/// decode exactly into them is a failure. Missing packets and failures are holes of
/// `packets × lines_per_packet` lines; a single hole of unknown size (packets lost at the end, or
/// an unknown count) takes the lines the image structure leaves. With holes, the file is recovered
/// with zero fill only when `fill_missing` is on and the sizes fit the image structure; otherwise
/// it is discarded.
#[must_use]
pub fn decompress(
    file: &AssembledFile<'_>,
    headers: &LritHeaders<'_>,
    setup: &RiceSetup,
    fill_missing: bool,
) -> Outcome {
    let Ok(mut rice) = RiceDecoder::new(setup.parameters) else {
        return Outcome::Discarded {
            reason: "Rice parameters out of range",
            failures: 0,
        };
    };
    let header_octets = headers.len();
    let mut out = Vec::with_capacity(header_octets + setup.data_octets());
    out.extend_from_slice(&file.data[..header_octets]);
    let mut decoded = 0usize;
    let mut known_fill = 0usize;
    let mut holes: Vec<Hole> = Vec::new();
    let mut failures = 0u64;
    let mut missing = file.missing.iter().peekable();
    let lines_of = |packets: Option<u64>| {
        packets
            .and_then(|p| usize::try_from(p).ok())
            .and_then(|p| p.checked_mul(setup.lines_per_packet))
    };
    let add = |holes: &mut Vec<Hole>, decoded: usize, known: &mut usize, lines: Option<usize>| {
        if let Some(n) = lines {
            *known = known.saturating_add(n);
        }
        holes.push((decoded, lines));
    };
    for segment in file.segments {
        while let Some(part) = missing.next_if(|m| m.at <= segment.offset) {
            add(&mut holes, decoded, &mut known_fill, lines_of(part.packets));
        }
        let end = segment.offset + segment.len;
        let start = segment.offset.max(header_octets);
        if start >= end {
            continue;
        }
        let left = setup.lines.saturating_sub(decoded + known_fill);
        let want = setup.lines_per_packet.min(left);
        let before = out.len();
        let result = rice.decode(&file.data[start..end], want, &mut out);
        if want == 0 || result != Ok(want) {
            // Beyond the image structure, or not decoded: the packet's lines become a hole.
            out.truncate(before);
            failures += 1;
            add(
                &mut holes,
                decoded,
                &mut known_fill,
                Some(if want == 0 {
                    setup.lines_per_packet
                } else {
                    want
                }),
            );
            continue;
        }
        decoded += want;
    }
    for part in missing {
        add(&mut holes, decoded, &mut known_fill, lines_of(part.packets));
    }
    if holes.is_empty() {
        set_data_length(&mut out, header_octets);
        return Outcome::Done(Decompressed {
            file: out,
            filled: Vec::new(),
            failures,
        });
    }
    let discard = |reason| Outcome::Discarded { reason, failures };
    if !fill_missing {
        return discard("incomplete; recovery is off");
    }
    // Sizes: at most one unknown hole, which takes what the image structure leaves.
    let unknown = holes.iter().filter(|h| h.1.is_none()).count();
    let placed = decoded.saturating_add(known_fill);
    let remainder = match (unknown, setup.lines.checked_sub(placed)) {
        (_, None) => return discard("missing sizes exceed the image structure"),
        (0, Some(_)) => 0,
        (1, Some(rest)) => rest,
        _ => return discard("several holes of unknown size"),
    };
    let (file, filled) = fill(&out, header_octets, &holes, remainder, setup);
    Outcome::Done(Decompressed {
        file,
        filled,
        failures,
    })
}

/// The decompressed file with the fill of `holes` inserted (`remainder` lines for the hole of
/// unknown size) and its data field length set, and the fill ranges.
fn fill(
    out: &[u8],
    header_octets: usize,
    holes: &[Hole],
    remainder: usize,
    setup: &RiceSetup,
) -> (Vec<u8>, Vec<Range<usize>>) {
    let line_octets = setup.parameters.octets_per_line();
    let mut recovered = Vec::with_capacity(header_octets + setup.data_octets());
    recovered.extend_from_slice(&out[..header_octets]);
    let data = &out[header_octets..];
    let mut filled = Vec::with_capacity(holes.len());
    let mut from = 0usize;
    for &(at, lines) in holes {
        let to = at * line_octets;
        recovered.extend_from_slice(&data[from..to]);
        from = to;
        let octets = lines.unwrap_or(remainder) * line_octets;
        if octets > 0 {
            filled.push(recovered.len()..recovered.len() + octets);
            recovered.resize(recovered.len() + octets, FILL_OCTET);
        }
    }
    recovered.extend_from_slice(&data[from..]);
    set_data_length(&mut recovered, header_octets);
    (recovered, filled)
}

/// Sets the primary header's data field length (octets 8–15, bits) to the data after the headers.
fn set_data_length(file: &mut [u8], header_octets: usize) {
    let bits = ((file.len() - header_octets) as u64) * 8;
    file[8..16].copy_from_slice(&bits.to_be_bytes());
}
