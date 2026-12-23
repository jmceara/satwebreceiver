// SPDX-License-Identifier: GPL-3.0-or-later

//! HRIT image processing (task 085): segment grouping and placement, closing rules, incomplete
//! images, limits, the PNG encoding at the bit depth transmitted, the metadata record, and the
//! reference images of task 200 pixel for pixel.
//!
//! Reference data (`tests/data/goes-hrit`): the mesoscale set is in Git and always runs; the
//! full-disk sets need their external LRIT files (`<set>/external/lrit/` or
//! `$SWR_REFERENCE_DATA/<set>/external/lrit/`):
//! `cargo test -p swr-plugin-goes-hrit --release --test image -- --ignored ext_`.
//! The expected pixels are the SHA-256 of the matrices in the manifests, made by
//! `tools/image-pixel-reference.py` from goeslrit's files and goesproc's PNG output.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::print_stdout
)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use proptest::prelude::*;
use sha2::{Digest, Sha256};
use swr_core::{FileUnit, MAX_FILE_UNIT_BOUND, ProfileId, Unit};
use swr_plugin::Output;
use swr_plugin_goes_hrit::Selection;
use swr_plugin_goes_hrit::image::{
    Closed, DiscardedImage, ImageHandler, ImageLimits, ImageReport, ImageStatus, MAX_DISCARD_NOTES,
    ancillary_pairs, describe, keeps_image, profile_max_open_images,
};
use swr_plugin_goes_hrit::lrit::{ProductHandler, ProductKind, ReconstructedFile};
use swr_plugin_goes_hrit::png::{encode_gray, png_depth};
use swr_plugin_goes_hrit::product::RECORD_KIND;

// ---- Synthetic LRIT image files. ----

fn record(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut r = vec![kind];
    r.extend_from_slice(&u16::try_from(payload.len() + 3).unwrap().to_be_bytes());
    r.extend_from_slice(payload);
    r
}

/// One image file: what its headers say and its data field.
#[derive(Clone, Debug)]
struct Spec {
    product_id: u16,
    identifier: u16,
    /// `None`: a single-file image (no segment record).
    segment: Option<u16>,
    max_segment: u16,
    width: u16,
    height: u16,
    start_line: u16,
    columns: u16,
    lines: u16,
    bits: u8,
    time: &'static str,
    channel: &'static str,
    region: &'static str,
    annotation: String,
    data: Vec<u8>,
}

impl Spec {
    fn bytes(&self) -> Vec<u8> {
        let mut headers = Vec::new();
        let mut structure = vec![self.bits];
        structure.extend_from_slice(&self.columns.to_be_bytes());
        structure.extend_from_slice(&self.lines.to_be_bytes());
        structure.push(0);
        headers.extend(record(1, &structure));
        let mut navigation = b"geos(-75.0)".to_vec();
        navigation.resize(32, b' ');
        for v in [
            20_425_338i32,
            20_425_338,
            2711,
            2711 - i32::from(self.start_line),
        ] {
            navigation.extend_from_slice(&v.to_be_bytes());
        }
        headers.extend(record(2, &navigation));
        headers.extend(record(
            3,
            b"$HALFTONE:=8\n_NAME:=toa_brightness_temperature\n_UNIT:=K\n255:=197.31\n",
        ));
        headers.extend(record(4, self.annotation.as_bytes()));
        let ancillary = format!(
            "Time of frame start = {};Satellite = G19;Channel = {};Region = {};Segmented = {}",
            self.time,
            self.channel,
            self.region,
            if self.segment.is_some() { "yes" } else { "no" }
        );
        headers.extend(record(6, ancillary.as_bytes()));
        if let Some(n) = self.segment {
            let mut s = Vec::new();
            for v in [
                self.identifier,
                n,
                0,
                self.start_line,
                self.max_segment,
                self.width,
                self.height,
            ] {
                s.extend_from_slice(&v.to_be_bytes());
            }
            headers.extend(record(128, &s));
        }
        let mut noaa = b"NOAA".to_vec();
        for v in [self.product_id, 13, 0] {
            noaa.extend_from_slice(&v.to_be_bytes());
        }
        noaa.push(1);
        headers.extend(record(129, &noaa));
        let total = u32::try_from(16 + headers.len()).unwrap();
        let mut f = vec![0, 0, 16, 0];
        f.extend_from_slice(&total.to_be_bytes());
        f.extend_from_slice(&(self.data.len() as u64 * 8).to_be_bytes());
        f.extend(headers);
        f.extend_from_slice(&self.data);
        f
    }

    fn file(&self) -> ReconstructedFile {
        let bytes = self.bytes();
        ReconstructedFile {
            channel: 1,
            apid: 400,
            file_counter: self.segment.unwrap_or(0),
            decompressed: Some(bytes.clone()),
            compressed: true,
            kind: ProductKind::Image,
            name: match self.segment {
                Some(n) => format!("{}_{n:03}.lrit", self.annotation.trim_end_matches(".lrit")),
                None => self.annotation.clone(),
            },
            complete: true,
            missing: Vec::new(),
            filled: Vec::new(),
            first_time: None,
            last_time: None,
            bytes,
        }
    }
}

/// A test image of `width` × `height` 8-bit samples: a deterministic pattern.
fn pattern(width: usize, height: usize, seed: u8) -> Vec<u8> {
    (0..width * height)
        .map(|i| {
            let (x, y) = (i % width, i / width);
            (x as u8).wrapping_mul(3) ^ (y as u8).wrapping_add(seed)
        })
        .collect()
}

/// The segments of a `width` × `height` 8-bit image cut into `count` bands (the last one takes the
/// rest, like the GOES-18 full disk).
fn segments(
    pixels: &[u8],
    width: u16,
    height: u16,
    count: u16,
    identifier: u16,
    time: &'static str,
) -> Vec<Spec> {
    let band = height / count;
    (0..count)
        .map(|n| {
            let start = n * band;
            let lines = if n == count - 1 { height - start } else { band };
            let w = usize::from(width);
            let from = usize::from(start) * w;
            Spec {
                product_id: 19,
                identifier,
                segment: Some(n),
                max_segment: count,
                width,
                height,
                start_line: start,
                columns: width,
                lines,
                bits: 8,
                time,
                channel: "13",
                region: "Full Disk",
                annotation: format!("OR_ABI-L2-CMIPF-M6C13_G19_s{identifier}_e0_c0.lrit"),
                data: pixels[from..from + usize::from(lines) * w].to_vec(),
            }
        })
        .collect()
}

fn handler(limits: ImageLimits) -> (ImageHandler, Arc<ImageReport>) {
    let report = Arc::new(ImageReport::default());
    (ImageHandler::new(limits, Arc::clone(&report)), report)
}

fn small_limits() -> ImageLimits {
    ImageLimits {
        max_open: 3,
        max_columns: 512,
        max_lines: 512,
        timeout: Duration::from_secs(60),
        ..ImageLimits::default()
    }
}

fn units(output: &mut Output) -> Vec<FileUnit> {
    output
        .drain()
        .map(|u| match u {
            Unit::File(f) => f,
            other => panic!("{other:?}"),
        })
        .collect()
}

/// Feeds files, then flushes; returns every unit.
fn run(h: &mut ImageHandler, files: &[ReconstructedFile]) -> Vec<FileUnit> {
    let mut all = Vec::new();
    for f in files {
        let mut output = Output::with_capacity(h.max_outputs());
        h.handle(f, &mut output);
        all.extend(units(&mut output));
    }
    let mut output = Output::with_capacity(64);
    h.flush(&mut output);
    assert!(!h.pending());
    all.extend(units(&mut output));
    all
}

/// The images among `units`: (unit, record lines as a map).
fn images(units: &[FileUnit]) -> Vec<(FileUnit, BTreeMap<String, String>)> {
    let mut out = Vec::new();
    for (i, u) in units.iter().enumerate() {
        if u.kind().starts_with("image-") {
            let r = &units[i + 1];
            assert_eq!(r.kind(), RECORD_KIND);
            assert_eq!(r.name(), format!("{}.record", u.name()));
            let text = std::str::from_utf8(r.content()).unwrap();
            let map = text
                .lines()
                .map(|l| {
                    let (k, v) = l.split_once('=').unwrap();
                    (k.to_owned(), v.to_owned())
                })
                .collect();
            out.push((u.clone(), map));
        }
    }
    out
}

// ---- A PNG decoder for the tests (all five filters, depths 1–16, grayscale). ----

struct Decoded {
    width: usize,
    height: usize,
    depth: u8,
    significant: Option<u8>,
    samples: Vec<u16>,
}

fn crc(data: &[u8]) -> u32 {
    swr_plugin_goes_hrit::emwin::crc32(data)
}

fn decode_png(png: &[u8]) -> Decoded {
    assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    let mut at = 8;
    let (mut width, mut height, mut depth, mut significant) = (0, 0, 0, None);
    let mut idat = Vec::new();
    let mut chunks = Vec::new();
    while at < png.len() {
        let n = u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
        let kind = &png[at + 4..at + 8];
        let body = &png[at + 8..at + 8 + n];
        let stored = u32::from_be_bytes(png[at + 8 + n..at + 12 + n].try_into().unwrap());
        assert_eq!(stored, crc(&png[at + 4..at + 8 + n]), "chunk CRC");
        chunks.push(String::from_utf8(kind.to_vec()).unwrap());
        match kind {
            b"IHDR" => {
                width = u32::from_be_bytes(body[..4].try_into().unwrap()) as usize;
                height = u32::from_be_bytes(body[4..8].try_into().unwrap()) as usize;
                depth = body[8];
                assert_eq!(
                    &body[9..],
                    &[0, 0, 0, 0],
                    "grayscale, deflate, filter 0, no interlace"
                );
            }
            b"sBIT" => significant = Some(body[0]),
            b"IDAT" => idat.extend_from_slice(body),
            _ => {}
        }
        at += 12 + n;
    }
    assert_eq!(chunks.first().map(String::as_str), Some("IHDR"));
    assert_eq!(chunks.last().map(String::as_str), Some("IEND"));
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib(&idat).unwrap();
    let row = (width * usize::from(depth)).div_ceil(8);
    let step = usize::from(depth).div_ceil(8);
    assert_eq!(raw.len(), height * (row + 1));
    let mut previous = vec![0u8; row];
    let mut samples = Vec::with_capacity(width * height);
    for y in 0..height {
        let filter = raw[y * (row + 1)];
        let mut line = raw[y * (row + 1) + 1..(y + 1) * (row + 1)].to_vec();
        for i in 0..row {
            let a = if i >= step { line[i - step] } else { 0 };
            let b = previous[i];
            let c = if i >= step { previous[i - step] } else { 0 };
            let p = match filter {
                0 => 0,
                1 => a,
                2 => b,
                3 => a.midpoint(b),
                4 => {
                    let p = i16::from(a) + i16::from(b) - i16::from(c);
                    let (pa, pb, pc) = (
                        (p - i16::from(a)).abs(),
                        (p - i16::from(b)).abs(),
                        (p - i16::from(c)).abs(),
                    );
                    if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    }
                }
                f => panic!("filter {f}"),
            };
            line[i] = line[i].wrapping_add(p);
        }
        for x in 0..width {
            samples.push(match depth {
                16 => u16::from_be_bytes([line[2 * x], line[2 * x + 1]]),
                8 => u16::from(line[x]),
                d => {
                    let d = usize::from(d);
                    let bit = x * d;
                    u16::from((line[bit / 8] >> (8 - d - bit % 8)) & ((1 << d) - 1) as u8)
                }
            });
        }
        previous = line;
    }
    Decoded {
        width,
        height,
        depth,
        significant,
        samples,
    }
}

fn eight_bit(d: &Decoded) -> Vec<u8> {
    d.samples
        .iter()
        .map(|&s| u8::try_from(s).unwrap())
        .collect()
}

const T1: &str = "2026-11-14T17:00:20.8Z";
const T2: &str = "2026-11-14T17:10:20.8Z";

// ---- The PNG encoder. ----

#[test]
fn the_png_keeps_every_value_at_the_bit_depth_transmitted() {
    for bits in 1..=16u8 {
        let (w, h) = (37, 5);
        let per = if bits > 8 { 2 } else { 1 };
        let max = (1u32 << bits) - 1;
        let values: Vec<u16> = (0..w * h)
            .map(|i| u16::try_from((i as u32 * 7919) % (max + 1)).unwrap())
            .collect();
        let mut buffer = Vec::new();
        for &v in &values {
            if per == 2 {
                buffer.extend_from_slice(&v.to_be_bytes());
            } else {
                buffer.push(u8::try_from(v).unwrap());
            }
        }
        let png = encode_gray(&buffer, w, h, bits, 1 << 20).unwrap();
        let d = decode_png(&png);
        assert_eq!((d.width, d.height), (w, h));
        assert_eq!(Some(d.depth), png_depth(bits), "{bits} bits");
        assert_eq!(
            d.samples, values,
            "{bits} bits: values unchanged, never scaled"
        );
        let sbit = (d.depth != bits).then_some(bits);
        assert_eq!(d.significant, sbit, "{bits} bits");
    }
}

#[test]
fn the_png_refuses_what_it_cannot_encode() {
    use swr_plugin_goes_hrit::png::PngError;
    assert_eq!(encode_gray(&[0; 4], 2, 2, 0, 1 << 20), Err(PngError::Depth));
    assert_eq!(
        encode_gray(&[0; 4], 2, 2, 17, 1 << 20),
        Err(PngError::Depth)
    );
    assert_eq!(
        encode_gray(&[0; 3], 2, 2, 8, 1 << 20),
        Err(PngError::Dimensions)
    );
    assert_eq!(
        encode_gray(&[], 0, 0, 8, 1 << 20),
        Err(PngError::Dimensions)
    );
    // Noise does not compress: over a small limit the encoding stops.
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let noise: Vec<u8> = (0..256 * 256)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state.to_be_bytes()[0]
        })
        .collect();
    assert_eq!(
        encode_gray(&noise, 256, 256, 8, 4096),
        Err(PngError::TooLarge)
    );
}

// ---- Description. ----

#[test]
fn region_channel_satellite_and_time_come_from_the_documented_fields() {
    let spec = Spec {
        product_id: 19,
        identifier: 1,
        segment: None,
        max_segment: 1,
        width: 4,
        height: 2,
        start_line: 0,
        columns: 4,
        lines: 2,
        bits: 8,
        time: "2026-11-14T16:52:25.4Z",
        channel: "7",
        region: "Mesoscale",
        annotation: "OR_ABI-L2-CMIPM2-M6C07_G19_s20263181652254_e1_c2.lrit".to_owned(),
        data: vec![1; 8],
    };
    let bytes = spec.bytes();
    let headers = swr_decoder::lrit::LritHeaders::parse(&bytes).unwrap();
    let d = describe(&headers);
    assert_eq!(d.satellite.as_deref(), Some("GOES-19"));
    assert_eq!(d.product.as_deref(), Some("CMIP"));
    assert_eq!(d.region.as_deref(), Some("M2"));
    assert_eq!(d.channel.as_deref(), Some("7"));
    assert_eq!(d.time.as_deref(), Some("2026-11-14T16:52:25.4Z"));
    assert_eq!(d.name().as_deref(), Some("GOES19_M2_CH07_20261114T165225Z"));

    // Unknown values stay raw and never make a name.
    let odd = Spec {
        product_id: 77,
        region: "Somewhere/../x",
        channel: "C-odd",
        time: "yesterday",
        annotation: "odd".to_owned(),
        ..spec
    };
    let bytes = odd.bytes();
    let d = describe(&swr_decoder::lrit::LritHeaders::parse(&bytes).unwrap());
    assert_eq!(d.satellite, None);
    assert_eq!(d.region.as_deref(), Some("Somewhere/../x"));
    assert_eq!(d.channel.as_deref(), Some("C-odd"));
    assert_eq!(d.time, None);
    assert_eq!(d.name(), None);
    assert_eq!(
        ancillary_pairs("a = 1; b=2 ;broken; c = x=y"),
        [("a", "1"), ("b", "2"), ("c", "x=y")]
    );
}

/// Task 242: a Level 2+ product (cloud top temperature, `OR_ABI-L2-ACHTF`) has `Channel = N/A` in
/// its ancillary text. That is not a channel: it was stored as the channel `N/A` and the viewer
/// showed it as one.
#[test]
fn a_level_2_product_has_no_channel_and_keeps_its_product_code() {
    let spec = Spec {
        product_id: 19,
        identifier: 7,
        segment: Some(2),
        max_segment: 16,
        width: 4,
        height: 32,
        start_line: 4,
        columns: 4,
        lines: 2,
        bits: 8,
        time: "2026-11-14T22:00:20.8Z",
        channel: "N/A",
        region: "Full Disk",
        annotation: "OR_ABI-L2-ACHTF-M6_G19_s20263182200208_e20263182209516_c20263182212243.lrit"
            .to_owned(),
        data: vec![1; 8],
    };
    let bytes = spec.bytes();
    let d = describe(&swr_decoder::lrit::LritHeaders::parse(&bytes).unwrap());
    assert_eq!(d.channel, None, "N/A is not a channel");
    assert!(!d.channel_numeric);
    assert_eq!(d.product.as_deref(), Some("ACHT"));
    assert_eq!(d.region.as_deref(), Some("FD"));
    assert_eq!(d.satellite.as_deref(), Some("GOES-19"));
    assert_eq!(
        d.name(),
        None,
        "no channel, no CMI name: the file name is used"
    );
    // Whatever the case or the spelling of the producer.
    for value in ["n/a", " NA "] {
        let spec = Spec {
            channel: value,
            annotation: "OR_ABI-L2-ACHTF-M6_G19_s1_e2_c3.lrit".to_owned(),
            data: vec![1; 8],
            ..Spec {
                product_id: 19,
                identifier: 7,
                segment: None,
                max_segment: 1,
                width: 4,
                height: 2,
                start_line: 0,
                columns: 4,
                lines: 2,
                bits: 8,
                time: "2026-11-14T22:00:20.8Z",
                channel: "",
                region: "Full Disk",
                annotation: String::new(),
                data: Vec::new(),
            }
        };
        let bytes = spec.bytes();
        let d = describe(&swr_decoder::lrit::LritHeaders::parse(&bytes).unwrap());
        assert_eq!(d.channel, None, "{value:?}");
    }
    // The record of the delivered image has no channel pair, and the headers stay verbatim.
    let (mut h, _) = handler(small_limits());
    let out = run(&mut h, &[spec.file()]);
    let found = images(&out);
    assert_eq!(found.len(), 1);
    let r = &found[0].1;
    assert!(!r.contains_key("image.channel"));
    assert_eq!(r["image.product"], "ACHT");
    assert!(r["lrit.ancillary"].contains("Channel = N/A"));
}

/// A one-file image whose NOAA `product_id` is `product_id`, as a station pointed at GOES-19 sees
/// the files the broadcast relays (synthetic: the headers are those of the documented layout, the
/// pixels a pattern).
fn relayed_spec(product_id: u16, annotation: &str) -> Spec {
    Spec {
        product_id,
        identifier: 3,
        segment: None,
        max_segment: 1,
        width: 8,
        height: 4,
        start_line: 0,
        columns: 8,
        lines: 4,
        bits: 8,
        time: "2026-11-14T16:50:21.3Z",
        channel: "13",
        region: "Full Disk",
        annotation: annotation.to_owned(),
        data: pattern(8, 4, 5),
    }
}

/// Task 243 (synthetic stand-in; the real GOES-18 full disk is `ext_goes18_full_disk_*` below): the
/// satellite of an image is the one its NOAA `product_id` names, not the one the station points at.
/// The plugin never sees the reception profile, so a GOES-18 image relayed on the GOES-19 broadcast
/// is delivered as GOES-18 with its own name.
#[test]
fn a_relayed_goes_18_image_is_delivered_as_goes_18() {
    let (mut h, _) = handler(small_limits());
    let relayed = relayed_spec(18, "OR_ABI-L2-CMIPF-M6C13_G18_s20263181650213_e1_c2.lrit");
    let own = relayed_spec(19, "OR_ABI-L2-CMIPF-M6C13_G19_s20263181650213_e1_c2.lrit");
    let out = run(&mut h, &[relayed.file(), own.file()]);
    let found = images(&out);
    assert_eq!(found.len(), 2);
    let by_satellite = |name: &str| {
        found
            .iter()
            .find(|(_, r)| r["image.satellite"] == name)
            .unwrap_or_else(|| panic!("no image of {name}"))
    };
    let (unit, r) = by_satellite("GOES-18");
    assert_eq!(unit.kind(), "image-abi");
    assert_eq!(unit.name(), "GOES18_FD_CH13_20261114T165021Z.png");
    assert_eq!(r["noaa.product_id"], "18");
    assert_eq!(r["image.region"], "FD");
    assert_eq!(r["image.channel"], "13");
    assert_eq!(
        by_satellite("GOES-19").0.name(),
        "GOES19_FD_CH13_20261114T165021Z.png"
    );
}

/// Tasks 243 and 344: an image file whose NOAA `product_id` the plugin does not name (60 here, synthetic)
/// is delivered by the generic image path as `image-other`, with no satellite: nothing is invented,
/// and the record says that the origin is not identified, so the index does not take the satellite of
/// the reception for it.
#[test]
fn an_image_of_an_unnamed_product_is_stored_as_image_other_without_a_satellite() {
    let (mut h, _) = handler(small_limits());
    let unnamed = relayed_spec(60, "SOMETHING_202611141650_000.lrit");
    let out = run(&mut h, &[unnamed.file()]);
    let found = images(&out);
    assert_eq!(found.len(), 1);
    let (unit, r) = &found[0];
    assert_eq!(unit.kind(), "image-other");
    assert_eq!(r["noaa.product_id"], "60");
    assert_eq!(r["image.origin"], "not-identified");
    assert!(
        !r.contains_key("image.satellite"),
        "no satellite is guessed: {r:?}"
    );
    assert!(
        r["lrit.ancillary"].contains("Channel = 13"),
        "the headers stay verbatim"
    );
}

/// A relayed Himawari full disk of ten equal segments (**synthetic**: no recording holds one). The
/// layout is that of the public sources of LRIT-IMG-16 to -19: product 43, the file names of JMA,
/// segments numbered from 1; `origin` is the number of the first line in the segment records.
fn himawari_segments(band: &str, time: &str, seed: u8, origin: u16) -> (Vec<u8>, Vec<Spec>) {
    let (w, h, lines) = (50u16, 40u16, 4u16);
    let pixels = pattern(50, 40, seed);
    let specs = (1..=10u16)
        .map(|n| {
            let from = usize::from(n - 1) * 200;
            Spec {
                product_id: 43,
                identifier: 7,
                segment: Some(n),
                max_segment: 10,
                width: w,
                height: h,
                start_line: (n - 1) * lines + origin,
                columns: w,
                lines,
                bits: 8,
                time: "",
                channel: "",
                region: "",
                annotation: format!("IMG_DK01{band}_{time}_{n:03}.lrit"),
                data: pixels[from..from + 200].to_vec(),
            }
        })
        .collect();
    (pixels, specs)
}

#[test]
fn a_relayed_himawari_full_disk_is_assembled_and_named_by_its_own_files() {
    for origin in [0, 1] {
        let (mut h, report) = handler(small_limits());
        let (pixels, specs) = himawari_segments("IR1", "202612231500", 3, origin);
        // Any order, the tenth segment included.
        let files: Vec<_> = specs.iter().rev().map(Spec::file).collect();
        let out = run(&mut h, &files);
        let found = images(&out);
        assert_eq!(found.len(), 1);
        let (unit, r) = &found[0];
        assert_eq!(unit.name(), "HIMAWARI9_FD_IR1_20261223T150000Z.png");
        assert_eq!(unit.kind(), "image-other");
        assert_eq!(r["status"], "complete");
        assert_eq!(r["image.satellite"], "HIMAWARI-9");
        assert_eq!(r["image.channel"], "IR1");
        assert_eq!(r["image.region"], "FD");
        assert_eq!(r["image.time_utc"], "2026-12-23T15:00:00Z");
        assert!(!r.contains_key("image.origin"));
        let expected: Vec<u16> = pixels.iter().map(|&v| u16::from(v)).collect();
        assert_eq!(decode_png(unit.content()).samples, expected);
        assert_eq!(report.snapshot().unwrap().segments_discarded, 0);
    }
}

/// The bands of one scan arrive interleaved and may share the image identifier: they stay apart. A
/// missing segment is named by its own number.
#[test]
fn the_bands_of_a_himawari_scan_never_share_an_image() {
    let (mut h, _) = handler(small_limits());
    let (_, ir) = himawari_segments("IR1", "202612231500", 3, 0);
    let (_, mut wv) = himawari_segments("IR3", "202612231500", 90, 0);
    wv.retain(|s| s.segment != Some(10));
    let mut files = Vec::new();
    for (n, segment) in ir.iter().enumerate() {
        files.push(segment.file());
        files.extend(wv.get(n).map(Spec::file));
    }
    let out = run(&mut h, &files);
    let found = images(&out);
    assert_eq!(found.len(), 2);
    let of = |band: &str| {
        &found
            .iter()
            .find(|(_, r)| r["image.channel"] == band)
            .unwrap()
            .1
    };
    assert_eq!(of("IR1")["status"], "complete");
    assert_eq!(of("IR3")["status"], "incomplete");
    assert_eq!(of("IR3")["image.missing_segments"], "10");
}

/// A file of product 43 whose name does not follow the rule keeps its satellite and claims no band,
/// region or time.
#[test]
fn a_himawari_file_with_an_unknown_name_claims_no_band_or_time() {
    for name in [
        "IMG_DK01XYZ_202612231500_001.lrit",
        "IMG_FK03IR1_202612231500.lrit",
        "",
        "IMG_DK01",
    ] {
        let bytes = relayed_spec(43, name).bytes();
        let d = describe(&swr_decoder::lrit::LritHeaders::parse(&bytes).unwrap());
        assert_eq!(d.satellite.as_deref(), Some("HIMAWARI-9"), "{name}");
        assert_eq!((d.channel.as_ref(), d.region.as_ref()), (None, None));
        assert_eq!((d.time.as_ref(), d.name()), (None, None));
    }
    // A band the rule knows with a time that is not one.
    for time in ["202613231500", "20261223150", "2026122315é"] {
        let bytes = relayed_spec(43, &format!("IMG_DK01VIS_{time}_001.lrit")).bytes();
        let d = describe(&swr_decoder::lrit::LritHeaders::parse(&bytes).unwrap());
        assert_eq!((d.time.as_ref(), d.name()), (None, None), "{time}");
    }
}

#[test]
fn the_open_image_limit_follows_the_profile() {
    assert_eq!(profile_max_open_images(ProfileId::RaspberryPi3), 3);
    assert_eq!(profile_max_open_images(ProfileId::RaspberryPi4), 4);
    assert_eq!(profile_max_open_images(ProfileId::RaspberryPi5), 4);
    assert_eq!(profile_max_open_images(ProfileId::WindowsComputer), 6);
    let (mut h, _) = handler(ImageLimits::default());
    assert_eq!(
        h.max_open(),
        3,
        "the fallback profile until the stage gives one"
    );
    h.set_profile(ProfileId::LinuxComputer);
    assert_eq!(h.max_open(), 6);
    let (mut fixed, _) = handler(small_limits());
    fixed.set_profile(ProfileId::LinuxComputer);
    assert_eq!(fixed.max_open(), 3, "an explicit limit wins");
}

// ---- Complete images. ----

#[test]
fn a_segmented_image_is_assembled_pixel_for_pixel_with_its_record() {
    let (w, h) = (300u16, 170u16);
    let pixels = pattern(300, 170, 9);
    let files: Vec<ReconstructedFile> = segments(&pixels, w, h, 4, 4242, T1)
        .iter()
        .map(Spec::file)
        .collect();
    let (mut handler, report) = handler(small_limits());
    let out = run(&mut handler, &files);
    // Each file is forwarded as received.
    let originals: Vec<&FileUnit> = out.iter().filter(|u| u.kind() == "lrit-image").collect();
    assert_eq!(originals.len(), 4);
    assert_eq!(originals[0].content(), files[0].content());
    let found = images(&out);
    assert_eq!(found.len(), 1);
    let (unit, r) = &found[0];
    assert_eq!(unit.name(), "GOES19_FD_CH13_20261114T170020Z.png");
    assert_eq!(unit.kind(), "image-abi");
    assert!(unit.complete);
    assert_eq!(eight_bit(&decode_png(unit.content())), pixels);
    for (key, value) in [
        ("status", "complete"),
        ("image.satellite", "GOES-19"),
        ("image.product", "CMIP"),
        ("image.region", "FD"),
        ("image.channel", "13"),
        ("image.date", "2026-11-14"),
        ("image.time", "17:00:20.8"),
        ("image.time_utc", T1),
        ("image.format", "png"),
        ("image.columns", "300"),
        ("image.lines", "170"),
        ("image.bits_per_pixel", "8"),
        ("image.png_bit_depth", "8"),
        ("image.segments", "4"),
        ("image.segments_received", "4"),
        ("image.closed", "complete"),
        ("lrit.headers_from_segment", "0"),
        ("lrit.navigation.projection", "geos(-75.0)"),
        ("lrit.navigation.line_offset", "2711"),
        ("noaa.product_id", "19"),
        ("lrit.segment.image_identifier", "4242"),
    ] {
        assert_eq!(r.get(key).map(String::as_str), Some(value), "{key}");
    }
    // Calibration and ancillary text verbatim (escaped), never applied.
    assert_eq!(
        r["lrit.data_function"],
        "$HALFTONE:=8\\x0A_NAME:=toa_brightness_temperature\\x0A_UNIT:=K\\x0A255:=197.31\\x0A"
    );
    assert!(r["lrit.ancillary"].starts_with("Time of frame start = 2026-11-14T17:00:20.8Z;"));
    assert_eq!(r["image.sources"].split(',').count(), 4);
    assert!(!r.contains_key("image.missing_segments"));
    let s = report.snapshot().unwrap();
    assert_eq!(
        (
            s.files,
            s.segments_received,
            s.images_complete,
            s.images_incomplete
        ),
        (4, 4, 1, 0)
    );
    assert_eq!((s.open_images, s.open_octets), (0, 0));
    assert_eq!(s.peak_open_octets, 300 * 170);
    assert_eq!(s.images_received(), 1);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Any arrival order of a complete segment set gives the same image.
    #[test]
    fn any_arrival_order_gives_the_same_image(order in Just((0..6usize).collect::<Vec<_>>()).prop_shuffle()) {
        let pixels = pattern(64, 61, 3);
        let specs = segments(&pixels, 64, 61, 6, 7, T1);
        let files: Vec<ReconstructedFile> = order.iter().map(|&i| specs[i].file()).collect();
        let (mut h, _) = handler(small_limits());
        let found = images(&run(&mut h, &files));
        prop_assert_eq!(found.len(), 1);
        prop_assert!(found[0].0.complete);
        prop_assert_eq!(eight_bit(&decode_png(found[0].0.content())), pixels.clone());
        let in_order: Vec<ReconstructedFile> = specs.iter().map(Spec::file).collect();
        let (mut h2, _) = handler(small_limits());
        let reference = images(&run(&mut h2, &in_order));
        prop_assert_eq!(found[0].0.content(), reference[0].0.content());
        prop_assert_eq!(&found[0].1, &reference[0].1);
    }

    /// No input panics, memory stays within the limits and every record line is `key=value`.
    #[test]
    fn arbitrary_headers_and_data_never_panic(
        files in proptest::collection::vec(
            (any::<[u16; 7]>(), any::<u8>(), any::<u16>(), any::<u16>(), proptest::collection::vec(any::<u8>(), 0..600)),
            1..8,
        )
    ) {
        let limits = ImageLimits { max_open: 2, max_columns: 64, max_lines: 64, ..small_limits() };
        let (mut h, report) = handler(limits);
        let mut all = Vec::new();
        for (seg, bits, columns, lines, data) in files {
            let spec = Spec {
                product_id: 19,
                identifier: seg[0],
                segment: Some(seg[1] % 4),
                max_segment: seg[4] % 5,
                width: seg[5] % 80,
                height: seg[6] % 80,
                start_line: seg[3] % 80,
                columns: columns % 80,
                lines: lines % 80,
                bits: bits % 20,
                time: T1,
                channel: "13",
                region: "Full Disk",
                annotation: "OR_ABI-L2-CMIPF-M6C13_G19_s1_e2_c3.lrit".to_owned(),
                data,
            };
            let mut output = Output::with_capacity(h.max_outputs());
            h.handle(&spec.file(), &mut output);
            all.extend(units(&mut output));
            // Truncated and shuffled headers too.
            let mut damaged = spec.file();
            let cut = damaged.bytes.len() / 2;
            damaged.bytes.truncate(cut);
            damaged.decompressed = Some(damaged.bytes.clone());
            h.handle(&damaged, &mut output);
            all.extend(units(&mut output));
            let s = report.snapshot().unwrap();
            prop_assert!(s.open_images <= 2);
            prop_assert!(s.open_octets <= 2 * 64 * 64 * 2);
        }
        let mut output = Output::with_capacity(64);
        h.flush(&mut output);
        all.extend(units(&mut output));
        for (unit, record) in images(&all) {
            prop_assert!(!unit.name().starts_with('.') && !unit.name().contains(['/', '\\']));
            prop_assert!(record.contains_key("status"));
        }
    }
}

// ---- Incomplete images. ----

fn missing_case(drop: &[u16]) -> (FileUnit, BTreeMap<String, String>, Vec<u8>, ImageStatus) {
    let pixels = pattern(120, 100, 1);
    let specs = segments(&pixels, 120, 100, 5, 11, T1);
    let files: Vec<ReconstructedFile> = specs
        .iter()
        .filter(|s| !drop.contains(&s.segment.unwrap()))
        .map(Spec::file)
        .collect();
    let (mut h, report) = handler(small_limits());
    let found = images(&run(&mut h, &files));
    assert_eq!(found.len(), 1, "an incomplete image is still delivered");
    let (unit, record) = found.into_iter().next().unwrap();
    (unit, record, pixels, report.snapshot().unwrap())
}

#[test]
fn missing_first_middle_and_last_segments_are_filled_listed_and_marked() {
    for (drop, lines) in [
        (vec![0u16], "0-19"),
        (vec![2], "40-59"),
        (vec![4], "80-99"),
        (vec![1, 3], "20-39,60-79"),
    ] {
        let (unit, r, pixels, s) = missing_case(&drop);
        assert!(!unit.complete, "{drop:?}: never marked complete");
        assert_eq!(r["status"], "incomplete");
        assert_eq!(r["reason"], "segments missing; filled");
        assert_eq!(r["image.closed"], "end-of-stream");
        let listed: Vec<String> = drop.iter().map(ToString::to_string).collect();
        assert_eq!(r["image.missing_segments"], listed.join(","));
        assert_eq!(r["image.missing_lines"], lines);
        assert_eq!(r["image.fill_value"], "0");
        assert_eq!(r["image.segments_received"], (5 - drop.len()).to_string());
        let got = eight_bit(&decode_png(unit.content()));
        for y in 0..100 {
            let row = &got[y * 120..(y + 1) * 120];
            if drop.contains(&u16::try_from(y / 20).unwrap()) {
                assert!(row.iter().all(|&v| v == 0), "{drop:?}: line {y} is fill");
            } else {
                assert_eq!(row, &pixels[y * 120..(y + 1) * 120], "{drop:?}: line {y}");
            }
        }
        assert_eq!(
            (s.images_complete, s.images_incomplete, s.closed_at_end),
            (0, 1, 1)
        );
        if drop == [0] {
            // The headers of the lowest segment received are kept.
            assert_eq!(r["lrit.headers_from_segment"], "1");
        }
    }
}

#[test]
fn lines_lost_inside_a_segment_are_listed_as_filled() {
    let pixels = pattern(50, 40, 5);
    let specs = segments(&pixels, 50, 40, 2, 3, T1);
    let mut files: Vec<ReconstructedFile> = specs.iter().map(Spec::file).collect();
    // Segment 1 recovered with lines 5–7 of it (image lines 25–27) as fill.
    let second = &mut files[1];
    let header = second.content().len() - 20 * 50;
    for b in &mut second.decompressed.as_mut().unwrap()[header + 5 * 50..header + 8 * 50] {
        *b = 0;
    }
    let lost = header + 5 * 50..header + 8 * 50;
    second.filled = vec![lost];
    second.complete = false;
    let (mut h, report) = handler(small_limits());
    let found = images(&run(&mut h, &files));
    let (unit, r) = &found[0];
    assert!(!unit.complete);
    assert_eq!(r["status"], "incomplete");
    assert_eq!(r["reason"], "lines lost in transmission; filled");
    assert_eq!(r["image.filled_lines"], "25-27");
    assert_eq!(r["image.filled_line_count"], "3");
    assert_eq!(r["image.recovered_files"], "1");
    assert!(!r.contains_key("image.missing_segments"));
    assert_eq!(r["image.closed"], "complete", "every segment arrived");
    assert_eq!(report.snapshot().unwrap().images_incomplete, 1);
}

#[test]
fn a_duplicate_segment_is_counted_and_the_first_kept() {
    let pixels = pattern(40, 40, 2);
    let specs = segments(&pixels, 40, 40, 2, 5, T1);
    let mut twin = specs[0].clone();
    twin.data = vec![0xAA; twin.data.len()];
    let files = vec![specs[0].file(), twin.file(), specs[1].file()];
    let (mut h, report) = handler(small_limits());
    let found = images(&run(&mut h, &files));
    assert_eq!(found.len(), 1);
    assert!(found[0].0.complete);
    assert_eq!(eight_bit(&decode_png(found[0].0.content())), pixels);
    let s = report.snapshot().unwrap();
    assert_eq!(
        (s.duplicates, s.segments_discarded, s.segments_received),
        (1, 1, 2)
    );
}

#[test]
fn a_newer_image_of_the_same_product_closes_the_older_one_and_late_segments_are_refused() {
    let old = segments(&pattern(30, 30, 1), 30, 30, 3, 100, T1);
    let new = segments(&pattern(30, 30, 2), 30, 30, 3, 101, T2);
    let files = vec![
        old[0].file(),
        old[1].file(),
        new[0].file(),
        old[2].file(),
        new[1].file(),
        new[2].file(),
    ];
    let (mut h, report) = handler(small_limits());
    let found = images(&run(&mut h, &files));
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].1["image.closed"], "superseded");
    assert_eq!(found[0].1["image.missing_segments"], "2");
    assert_eq!(found[0].1["image.time_utc"], T1);
    assert_eq!(found[1].1["image.closed"], "complete");
    assert_eq!(found[1].1["image.time_utc"], T2);
    let s = report.snapshot().unwrap();
    assert_eq!(
        (s.superseded, s.late, s.images_complete, s.images_incomplete),
        (1, 1, 1, 1)
    );
}

// ---- Limits. ----

#[test]
fn more_open_images_than_the_limit_evict_the_least_recently_updated() {
    let limits = ImageLimits {
        max_open: 2,
        ..small_limits()
    };
    let channels = ["7", "8", "9"];
    let mut sets = Vec::new();
    for (i, ch) in channels.iter().enumerate() {
        let mut s = segments(&pattern(20, 20, 1), 20, 20, 2, 200 + i as u16, T1);
        for spec in &mut s {
            spec.channel = ch;
        }
        sets.push(s);
    }
    let files = [
        sets[0][0].file(),
        sets[1][0].file(),
        sets[0][1].file(), // completes channel 7
        sets[1][1].file(), // completes channel 8
        sets[2][0].file(),
    ];
    let (mut h, report) = handler(limits);
    let mut out = Vec::new();
    for f in &files[..2] {
        let mut o = Output::with_capacity(h.max_outputs());
        h.handle(f, &mut o);
        out.extend(units(&mut o));
    }
    // A third image while two are open: the least recently updated (channel 7) is evicted.
    let mut o = Output::with_capacity(h.max_outputs());
    h.handle(&sets[2][0].file(), &mut o);
    h.settle(&mut o);
    out.extend(units(&mut o));
    let found = images(&out);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].1["image.channel"], "7");
    assert_eq!(found[0].1["image.closed"], "evicted");
    assert_eq!(found[0].1["status"], "incomplete");
    let s = report.snapshot().unwrap();
    assert_eq!((s.evicted, s.open_images), (1, 2));
    assert!(s.peak_open_octets <= 2 * 20 * 20 + 20 * 20);
}

#[test]
fn dimensions_beyond_the_maxima_are_refused_before_any_allocation() {
    let mut spec = segments(&pattern(20, 20, 1), 20, 20, 2, 9, T1).remove(0);
    spec.width = 60_000;
    spec.height = 60_000;
    let (mut h, report) = handler(small_limits());
    let out = run(&mut h, &[spec.file()]);
    assert_eq!(images(&out).len(), 0);
    let s = report.snapshot().unwrap();
    assert_eq!(
        (s.beyond_limits, s.segments_discarded, s.peak_open_octets),
        (1, 1, 0)
    );
}

#[test]
fn inconsistent_segments_are_rejected_and_counted() {
    let base = segments(&pattern(20, 20, 1), 20, 20, 2, 9, T1);
    let mut beyond_count = base[0].clone();
    beyond_count.segment = Some(2);
    let mut off_image = base[1].clone();
    off_image.start_line = 15;
    let mut short = base[1].clone();
    short.data.truncate(10);
    let mut other_geometry = base[1].clone();
    other_geometry.width = 21;
    other_geometry.data = vec![0; 21 * 10];
    other_geometry.columns = 21;
    let (mut h, report) = handler(small_limits());
    let files = vec![
        base[0].file(),
        beyond_count.file(),
        off_image.file(),
        short.file(),
        other_geometry.file(),
    ];
    let found = images(&run(&mut h, &files));
    assert_eq!(found.len(), 1, "the valid segment alone, closed at the end");
    assert_eq!(found[0].1["image.missing_segments"], "1");
    let s = report.snapshot().unwrap();
    assert_eq!(
        (s.inconsistent, s.segments_discarded, s.segments_received),
        (4, 4, 1)
    );
}

#[test]
fn an_image_without_segments_for_the_timeout_is_closed_incomplete() {
    let specs = segments(&pattern(20, 20, 1), 20, 20, 2, 9, T1);
    let mut first = specs[0].file();
    first.last_time = Some(Duration::from_secs(100));
    let (mut h, report) = handler(small_limits());
    let mut o = Output::with_capacity(h.max_outputs());
    h.handle(&first, &mut o);
    assert_eq!(
        h.tick(Duration::from_secs(150), &mut o),
        0,
        "within the timeout"
    );
    assert!(h.pending());
    let written = h.tick(Duration::from_secs(161), &mut o) + h.settle(&mut o);
    assert_eq!(written, 2);
    let found = images(&units(&mut o));
    assert_eq!(found[0].1["image.closed"], Closed::TimedOut.name());
    assert_eq!(found[0].1["received.stream_s"], "100.000");
    assert!(!h.pending());
    assert_eq!(report.snapshot().unwrap().timed_out, 1);
}

#[test]
fn the_flush_writes_as_far_as_the_output_has_room() {
    let (mut h, report) = handler(small_limits());
    for (i, ch) in ["7", "8"].iter().enumerate() {
        let mut spec = segments(&pattern(20, 20, 1), 20, 20, 2, 300 + i as u16, T1).remove(0);
        spec.channel = ch;
        let mut o = Output::with_capacity(h.max_outputs());
        h.handle(&spec.file(), &mut o);
    }
    let mut o = Output::with_capacity(3);
    assert_eq!(h.flush(&mut o), 2);
    assert!(h.pending(), "one image left for the next call");
    let mut o = Output::with_capacity(3);
    assert_eq!(h.flush(&mut o), 2);
    assert!(!h.pending());
    assert_eq!(report.snapshot().unwrap().closed_at_end, 2);
}

// ---- Bit depths, NWS images, undecoded files. ----

#[test]
fn images_of_other_bit_depths_keep_their_values() {
    for bits in [1u8, 4, 10, 12] {
        let (w, h) = (13usize, 3usize);
        let values: Vec<u16> = (0..w * h).map(|i| (i as u16 * 37) % (1 << bits)).collect();
        // Packed MSB first, no gaps across lines (LRIT-SEG-04).
        let mut data = vec![0u8; (w * h * usize::from(bits)).div_ceil(8)];
        for (i, &v) in values.iter().enumerate() {
            for k in 0..usize::from(bits) {
                if (v >> (usize::from(bits) - 1 - k)) & 1 == 1 {
                    let bit = i * usize::from(bits) + k;
                    data[bit / 8] |= 0x80 >> (bit % 8);
                }
            }
        }
        let spec = Spec {
            product_id: 19,
            identifier: 0,
            segment: None,
            max_segment: 1,
            width: 13,
            height: 3,
            start_line: 0,
            columns: 13,
            lines: 3,
            bits,
            time: T1,
            channel: "13",
            region: "Full Disk",
            annotation: "OR_ABI-L2-CMIPF-M6C13_G19_s1_e2_c3.lrit".to_owned(),
            data,
        };
        let (mut hd, _) = handler(small_limits());
        let found = images(&run(&mut hd, &[spec.file()]));
        let d = decode_png(found[0].0.content());
        assert_eq!(d.samples, values, "{bits} bits");
        assert_eq!(found[0].1["image.bits_per_pixel"], bits.to_string());
        assert!(found[0].0.complete);
        assert!(!found[0].1.contains_key("image.segments"));
    }
}

#[test]
fn an_nws_gif_image_is_delivered_as_received() {
    let gif = b"GIF89a\x02\x00\x02\x00rest-of-a-gif".to_vec();
    let spec = Spec {
        product_id: 6,
        identifier: 0,
        segment: None,
        max_segment: 1,
        width: 2,
        height: 2,
        start_line: 0,
        columns: 2,
        lines: 2,
        bits: 8,
        time: T1,
        channel: "",
        region: "",
        annotation: "20261114170000-pac24_latestBW.lrit".to_owned(),
        data: gif.clone(),
    };
    let mut file = spec.file();
    file.decompressed = None;
    let (mut h, report) = handler(small_limits());
    let out = run(&mut h, &[file.clone()]);
    let found = images(&out);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].0.name(), "20261114170000-pac24_latestBW.gif");
    assert_eq!(found[0].0.kind(), "image-nws");
    assert_eq!(found[0].0.content(), gif.as_slice());
    assert_eq!(found[0].1["image.format"], "gif");
    assert_eq!(found[0].1["image.product"], "NWS");
    // Its transport identifiers, like a PNG image's (task 086: the virtual channel inventory).
    assert_eq!(found[0].1["source.channel"], "1");
    assert_eq!(found[0].1["source.apid"], "400");
    // A compressed file of another coding: forwarded only.
    let mut other = file;
    other.bytes = Spec {
        data: b"\x00\x01binary".to_vec(),
        ..spec
    }
    .bytes();
    let out = run(&mut h, &[other]);
    assert_eq!(images(&out).len(), 0);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].kind(), "lrit-image");
    let s = report.snapshot().unwrap();
    assert_eq!(
        (s.images_complete, s.not_decoded, s.originals_forwarded),
        (1, 1, 2)
    );
}

// ---- The file reconstruction stage with the image handler. ----

#[test]
fn the_stage_publishes_images_received_only_with_an_image_handler() {
    use swr_core::{PerformanceProfile, SelectionReason};
    use swr_plugin::{BuildContext, StageFactory, WellKnown, resolve};
    use swr_plugin_goes_hrit::file_reconstruction::{FileReconstructionFactory, FileReport};

    let profile =
        PerformanceProfile::catalog(ProfileId::RaspberryPi3, SelectionReason::Board, None);
    let context = BuildContext {
        profile: &profile,
        input_rate: swr_plugin_goes_hrit::protocol::SYMBOL_RATE,
    };
    let plain = FileReconstructionFactory::new(Arc::new(FileReport::default()));
    let with_images = FileReconstructionFactory::new(Arc::new(FileReport::default())).with_handler(
        ImageHandler::builder(ImageLimits::default(), Arc::new(ImageReport::default())),
    );
    let parameters = resolve(plain.parameters(), &BTreeMap::new()).unwrap();
    let a = plain.build(&parameters, &context).unwrap();
    let b = with_images.build(&parameters, &context).unwrap();
    assert!(!a.well_known().contains(&WellKnown::ImagesReceived));
    assert!(b.well_known().contains(&WellKnown::ImagesReceived));
    let mut known = swr_plugin::KnownCounters::default();
    b.known_counters(&mut known);
    assert_eq!(known.get(WellKnown::ImagesReceived), Some(0));
    // Room for the images the handler may close per packet (3 open on a Raspberry Pi 3).
    assert!(b.info().max_outputs_per_input > a.info().max_outputs_per_input);
    // The declared output bound covers what is emitted (task 229): the file limit alone, or the
    // largest image the handler may write.
    let file_limit = 8192 * 1024;
    assert_eq!(a.info().output.unwrap().max_unit, file_limit);
    assert_eq!(b.info().output.unwrap().max_unit, MAX_FILE_UNIT_BOUND);
}

// ---- Reference images of task 200. ----

fn data_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/goes-hrit")
}

fn manifest(set: &str) -> serde_json::Value {
    let text = std::fs::read_to_string(data_dir().join(set).join("manifest.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn expected_hash(set: &str, path: &str) -> String {
    manifest(set)["expected"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["path"] == path)
        .unwrap_or_else(|| panic!("{set}: no {path}"))["sha256"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The input files of a set, from the repository or `$SWR_REFERENCE_DATA`; `None` when absent.
fn inputs(set: &str) -> Option<Vec<(String, Vec<u8>)>> {
    let roots: Vec<PathBuf> = std::iter::once(data_dir())
        .chain(std::env::var_os("SWR_REFERENCE_DATA").map(PathBuf::from))
        .collect();
    let m = manifest(set);
    let mut out = Vec::new();
    for e in m["inputs"].as_array().unwrap() {
        let rel = e["path"].as_str().unwrap();
        let path = roots
            .iter()
            .map(|r| r.join(set).join(rel))
            .find(|p| p.exists())?;
        let name = Path::new(rel).file_name()?.to_string_lossy().into_owned();
        out.push((name, std::fs::read(path).unwrap()));
    }
    Some(out)
}

/// A file of goeslrit (decompressed, headers as transmitted) as the stage delivers it.
fn goeslrit_file(name: &str, bytes: Vec<u8>) -> ReconstructedFile {
    ReconstructedFile {
        channel: 1,
        apid: 0,
        file_counter: 0,
        decompressed: Some(bytes.clone()),
        compressed: true,
        kind: ProductKind::Image,
        name: name.to_owned(),
        complete: true,
        missing: Vec::new(),
        filled: Vec::new(),
        first_time: None,
        last_time: None,
        bytes,
    }
}

fn sha(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut hex, b| {
            let _ = write!(hex, "{b:02x}");
            hex
        })
}

/// goesproc's fixed default mapping (`Image::fillSides`): runs of 255 at both ends of each line
/// become 0. Not applied by `SatWebReceiver` (deferred to Phase 10); applied here only to compare.
fn fill_sides(pixels: &[u8], width: usize) -> Vec<u8> {
    let mut out = pixels.to_vec();
    for row in out.chunks_exact_mut(width) {
        for v in row.iter_mut() {
            if *v != 0xFF {
                break;
            }
            *v = 0;
        }
        for v in row.iter_mut().rev() {
            if *v != 0xFF {
                break;
            }
            *v = 0;
        }
    }
    out
}

/// An image unit and its record lines.
type Found = (FileUnit, BTreeMap<String, String>);

/// Runs a set through the handler; checks every image against the manifest pixel hashes; returns
/// the images and the counters.
fn reference(
    set: &str,
    order: impl Fn(&mut [(String, Vec<u8>)]),
) -> Option<(Vec<Found>, ImageStatus)> {
    let mut files = inputs(set)?;
    order(&mut files);
    let files: Vec<ReconstructedFile> = files
        .into_iter()
        .map(|(n, b)| goeslrit_file(&n, b))
        .collect();
    let (mut h, report) = handler(ImageLimits::default());
    h.set_profile(ProfileId::RaspberryPi3);
    let found = images(&run(&mut h, &files));
    for (unit, record) in &found {
        let stem = unit.name().trim_end_matches(".png");
        let d = decode_png(unit.content());
        let pixels = eight_bit(&d);
        assert_eq!(
            sha(&pixels),
            expected_hash(set, &format!("output/{stem}.pixels")),
            "{set}: {stem}: transmitted pixels"
        );
        if unit.complete {
            assert_eq!(
                sha(&fill_sides(&pixels, d.width)),
                expected_hash(set, &format!("output/{stem}.goesproc.pixels")),
                "{set}: {stem}: goesproc's pixels after its default mapping"
            );
        }
        assert_eq!(record["image.columns"], d.width.to_string());
        assert_eq!(record["image.lines"], d.height.to_string());
        if let Some(dir) = std::env::var_os("SWR_IMAGE_OUT") {
            std::fs::write(Path::new(&dir).join(unit.name()), unit.content()).unwrap();
        }
    }
    Some((found, report.snapshot().unwrap()))
}

#[test]
fn the_mesoscale_reference_images_are_identical_pixel_for_pixel() {
    let (found, s) = reference("goes19-hrit-image-mesoscale", |_| {}).unwrap();
    let names: Vec<&str> = found.iter().map(|(u, _)| u.name()).collect();
    assert_eq!(
        names,
        [
            "GOES19_M1_CH07_20261114T165225Z.png",
            "GOES19_M1_CH13_20261114T165225Z.png"
        ],
        "goesproc's names"
    );
    for (unit, r) in &found {
        assert!(unit.complete);
        assert_eq!(r["status"], "complete");
        assert_eq!(r["image.satellite"], "GOES-19");
        assert_eq!(r["image.region"], "M1");
        assert_eq!(r["image.product"], "CMIP");
        assert_eq!(r["image.time_utc"], "2026-11-14T16:52:25.4Z");
        assert_eq!(r["image.columns"], "500");
        assert_eq!(r["image.bits_per_pixel"], "8");
        assert_eq!(r["lrit.navigation.projection"], "geos(-75.0)");
        assert_eq!(r["lrit.navigation.column_scaling"], "20425338");
        assert!(
            r["lrit.data_function"]
                .starts_with("$HALFTONE:=8\\x0A_NAME:=toa_brightness_temperature")
        );
        assert!(
            !r.contains_key("image.segments"),
            "mesoscale images are single files"
        );
    }
    assert_eq!(found[0].1["image.channel"], "7");
    assert_eq!(found[1].1["image.channel"], "13");
    assert_eq!(
        (s.images_complete, s.images_incomplete, s.segments_received),
        (2, 0, 2)
    );
}

fn reversed(files: &mut [(String, Vec<u8>)]) {
    files.reverse();
}

#[test]
#[ignore = "needs the external LRIT files of goes19-hrit-image-fulldisk"]
fn ext_goes19_full_disk_is_identical_pixel_for_pixel() {
    // Reversed: the segments arrive out of order on the broadcast too.
    let (found, s) = reference("goes19-hrit-image-fulldisk", reversed)
        .expect("external LRIT files of goes19-hrit-image-fulldisk");
    assert_eq!(found.len(), 1);
    let (unit, r) = &found[0];
    assert_eq!(unit.name(), "GOES19_FD_CH13_20261114T170020Z.png");
    assert!(unit.complete);
    assert_eq!(r["image.segments"], "16");
    assert_eq!(r["image.segments_received"], "16");
    assert_eq!(r["image.region"], "FD");
    assert_eq!(r["lrit.headers_from_segment"], "0");
    assert_eq!(r["lrit.navigation.line_offset"], "2711");
    assert_eq!(
        (s.images_complete, s.segments_received, s.peak_open_octets),
        (1, 16, 5424 * 5424)
    );
    println!("GOES-19 full disk: PNG {} octets", unit.content().len());
}

#[test]
#[ignore = "needs the external LRIT files of goes18-hrit-image-fulldisk"]
fn ext_goes18_full_disk_is_identical_pixel_for_pixel() {
    let (found, s) = reference("goes18-hrit-image-fulldisk", |_| {})
        .expect("external LRIT files of goes18-hrit-image-fulldisk");
    assert_eq!(found.len(), 1);
    let (unit, r) = &found[0];
    assert_eq!(unit.name(), "GOES18_FD_CH13_20261114T165021Z.png");
    assert!(unit.complete);
    assert_eq!(r["image.satellite"], "GOES-18");
    assert_eq!(r["lrit.navigation.projection"], "geos(-137.0)");
    assert_eq!(s.images_complete, 1);
    println!("GOES-18 full disk: PNG {} octets", unit.content().len());
}

#[test]
#[ignore = "needs the external LRIT files of goes19-hrit-image-incomplete"]
fn ext_goes19_incomplete_full_disk_is_filled_and_marked() {
    let (found, s) = reference("goes19-hrit-image-incomplete", |_| {})
        .expect("external LRIT files of goes19-hrit-image-incomplete");
    assert_eq!(
        found.len(),
        1,
        "Goestools writes none; SatWebReceiver writes it marked"
    );
    let (unit, r) = &found[0];
    assert!(!unit.complete);
    assert_eq!(r["status"], "incomplete");
    assert_eq!(r["image.missing_segments"], "5,6");
    assert_eq!(r["image.segments_received"], "14");
    assert_eq!(r["image.missing_lines"], "1695-2372");
    assert_eq!(r["image.missing_line_count"], "678");
    assert_eq!(r["image.closed"], "end-of-stream");
    assert_eq!((s.images_complete, s.images_incomplete), (0, 1));
}

#[test]
#[ignore = "needs the external LRIT files of goes19-hrit-image-incomplete"]
fn ext_goes19_incomplete_full_disk_is_discarded_below_the_floor_and_kept_above_it() {
    // Task 256: 14 of 16 segments (5 and 6 are missing).
    let inputs = inputs("goes19-hrit-image-incomplete")
        .expect("external LRIT files of goes19-hrit-image-incomplete");
    let files: Vec<ReconstructedFile> = inputs
        .into_iter()
        .map(|(n, b)| goeslrit_file(&n, b))
        .collect();
    let discarding = |floor: u8| {
        let (mut h, report) = discarding_below(Some(floor));
        h.set_profile(ProfileId::RaspberryPi3);
        let delivered = run(&mut h, &files);
        (delivered, report.snapshot().unwrap(), h.notes().drain())
    };
    for floor in [100, 88] {
        let (delivered, s, notes) = discarding(floor);
        assert_eq!(delivered, [], "floor {floor}: no file, no image, no record");
        assert_eq!((s.discarded_incomplete, s.images_incomplete), (1, 0));
        assert_eq!(s.segments_received, 14);
        assert_eq!(notes.len(), 1);
        assert_eq!(
            (notes[0].segments_received, notes[0].segments_total),
            (Some(14), Some(16))
        );
        assert_eq!(notes[0].region.as_deref(), Some("FD"));
    }
    // 14 of 16 is 87.5 percent: kept at 85, with its missing segments listed as before.
    let (delivered, s, notes) = discarding(85);
    let found = images(&delivered);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].1["image.missing_segments"], "5,6");
    assert_eq!((s.discarded_incomplete, s.images_incomplete), (0, 1));
    assert_eq!(notes, []);
}

// ---- The worst case (task 229, ADR-022). ----

/// The largest image of the broadcast with content that does not compress (white noise): its PNG
/// is larger than 16 MiB, within the file unit bound, and delivered.
#[test]
fn an_incompressible_image_of_the_largest_size_is_delivered() {
    let side = 5424u16;
    let mut state = 0x2545_F491_4F6C_DD1Du64;
    let pixels: Vec<u8> = (0..usize::from(side) * usize::from(side))
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state.to_be_bytes()[0]
        })
        .collect();
    let files: Vec<ReconstructedFile> = segments(&pixels, side, side, 16, 77, T1)
        .iter()
        .map(Spec::file)
        .collect();
    let (mut h, report) = handler(ImageLimits::default());
    let max_unit = h.max_unit();
    assert_eq!(max_unit, MAX_FILE_UNIT_BOUND);
    let found = images(&run(&mut h, &files));
    let s = report.snapshot().unwrap();
    assert_eq!((s.encoding_failures, s.images_complete), (0, 1));
    let png = found[0].0.content();
    println!("incompressible 5424 x 5424: PNG {} octets", png.len());
    assert!(png.len() > 16 << 20, "larger than the former bound");
    assert!(png.len() <= max_unit);
    assert_eq!(eight_bit(&decode_png(png)), pixels);
}

// ---- Discarding incomplete images (task 256). ----

/// The 16 segments of a 64 x 64 image, without the numbers in `missing` (from 0).
fn sixteen_segments_without(missing: &[u16]) -> Vec<ReconstructedFile> {
    segments(&pattern(64, 64, 9), 64, 64, 16, 256, T1)
        .iter()
        .enumerate()
        .filter(|(n, _)| !missing.contains(&(*n as u16)))
        .map(|(_, s)| s.file())
        .collect()
}

/// A handler under the default reception (the satellite images only, so no original file is
/// forwarded) that discards the images below `floor`.
fn discarding_below(floor: Option<u8>) -> (ImageHandler, Arc<ImageReport>) {
    let (mut h, report) = handler(ImageLimits::default());
    h.set_selection(Selection::IMAGES_ONLY.discarding_incomplete_below(floor));
    (h, report)
}

#[test]
fn the_decision_keeps_complete_images_and_judges_incomplete_ones_by_received_segments() {
    // Off: everything is kept, whatever arrived.
    assert!(keeps_image(None, false, Some((1, 16))));
    assert!(keeps_image(None, false, None));
    // A complete image is always kept.
    assert!(keeps_image(Some(100), true, Some((16, 16))));
    assert!(keeps_image(Some(100), true, None));
    // The default floor of 100 discards every incomplete image, even with all segments in (lines
    // lost in transmission).
    assert!(!keeps_image(Some(100), false, Some((14, 16))));
    assert!(!keeps_image(Some(100), false, Some((16, 16))));
    // 85 percent: 14 of 16 is 87.5 and is kept, 13 of 16 is 81.25 and is not.
    assert!(keeps_image(Some(85), false, Some((14, 16))));
    assert!(!keeps_image(Some(85), false, Some((13, 16))));
    // The floor itself is kept.
    assert!(keeps_image(Some(50), false, Some((8, 16))));
    assert!(!keeps_image(Some(50), false, Some((7, 16))));
    assert!(keeps_image(Some(1), false, Some((1, 16))));
    // An unknown segment count is incomplete whatever the floor, and a count of zero is unknown.
    assert!(!keeps_image(Some(1), false, None));
    assert!(!keeps_image(Some(85), false, Some((0, 0))));
}

#[test]
fn with_the_switch_on_a_fourteen_of_sixteen_image_is_discarded_and_counted() {
    let (mut h, report) = discarding_below(Some(100));
    let found = run(&mut h, &sixteen_segments_without(&[5, 6]));
    assert_eq!(found, [], "nothing is delivered: no image, no record");
    let s = report.snapshot().unwrap();
    assert_eq!(s.discarded_incomplete, 1);
    assert_eq!((s.images_complete, s.images_incomplete), (0, 0));
    assert_eq!(
        (s.segments_received, s.encoding_failures, s.output_failures),
        (14, 0, 0)
    );
    assert_eq!(s.closed_at_end, 1, "the reason it closed is still counted");
    let notes = h.notes().drain();
    assert_eq!(
        notes,
        vec![DiscardedImage {
            satellite: Some("GOES-19".to_owned()),
            product: Some("CMIP".to_owned()),
            channel: Some("13".to_owned()),
            region: Some("FD".to_owned()),
            time: Some(T1.to_owned()),
            segments_received: Some(14),
            segments_total: Some(16),
            floor: 100,
        }]
    );
    assert_eq!(h.notes().drain(), [], "one note per image, taken once");
}

#[test]
fn a_floor_of_eighty_five_percent_keeps_fourteen_of_sixteen_and_discards_thirteen() {
    let (mut h, report) = discarding_below(Some(85));
    let found = images(&run(&mut h, &sixteen_segments_without(&[5, 6])));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].1["status"], "incomplete");
    assert_eq!(found[0].1["image.missing_segments"], "5,6");
    assert_eq!(report.snapshot().unwrap().discarded_incomplete, 0);

    let (mut h, report) = discarding_below(Some(85));
    let found = run(&mut h, &sixteen_segments_without(&[5, 6, 7]));
    assert_eq!(found, []);
    let s = report.snapshot().unwrap();
    assert_eq!((s.discarded_incomplete, s.images_incomplete), (1, 0));
    assert_eq!(h.notes().drain()[0].segments_received, Some(13));
}

#[test]
fn with_the_switch_off_the_output_is_what_it_was() {
    let files = sixteen_segments_without(&[5, 6]);
    let (mut plain, plain_report) = handler(ImageLimits::default());
    plain.set_selection(Selection::IMAGES_ONLY);
    let reference = run(&mut plain, &files);
    let (mut off, off_report) = discarding_below(None);
    let with_option_off = run(&mut off, &files);
    assert_eq!(reference.len(), 2, "the image and its record");
    assert_eq!(reference, with_option_off, "byte for byte");
    let s = off_report.snapshot().unwrap();
    assert_eq!((s.images_incomplete, s.discarded_incomplete), (1, 0));
    assert_eq!(plain_report.snapshot().unwrap(), s);
    assert_eq!(off.notes().drain(), []);
}

#[test]
fn a_complete_image_is_unaffected_by_the_switch() {
    let files = sixteen_segments_without(&[]);
    let (mut on, report) = discarding_below(Some(100));
    let found = images(&run(&mut on, &files));
    assert_eq!(found.len(), 1);
    assert!(found[0].0.complete);
    assert_eq!(found[0].1["status"], "complete");
    let s = report.snapshot().unwrap();
    assert_eq!((s.images_complete, s.discarded_incomplete), (1, 0));
}

#[test]
fn an_image_still_being_received_is_never_discarded_before_it_is_finished() {
    let (mut h, report) = discarding_below(Some(100));
    let files = sixteen_segments_without(&[15]);
    let mut output = Output::with_capacity(h.max_outputs());
    for f in &files {
        h.handle(f, &mut output);
    }
    assert_eq!(units(&mut output), []);
    assert!(h.pending(), "open, waiting for the last segment");
    assert_eq!(report.snapshot().unwrap().discarded_incomplete, 0);
    assert_eq!(h.notes().drain(), []);
    // The last segment arrives: the image completes and is delivered.
    h.handle(
        &segments(&pattern(64, 64, 9), 64, 64, 16, 256, T1)[15].file(),
        &mut output,
    );
    h.settle(&mut output);
    let delivered = units(&mut output);
    assert_eq!(images(&delivered).len(), 1);
    assert_eq!(report.snapshot().unwrap().discarded_incomplete, 0);
}

#[test]
fn an_image_closed_by_the_timeout_below_the_floor_is_discarded_too() {
    let (mut h, report) = handler(ImageLimits {
        timeout: Duration::from_secs(60),
        ..ImageLimits::default()
    });
    h.set_selection(Selection::IMAGES_ONLY.discarding_incomplete_below(Some(100)));
    let mut output = Output::with_capacity(h.max_outputs());
    let mut stale = sixteen_segments_without(&[3]);
    for f in &mut stale {
        f.last_time = Some(Duration::from_secs(10));
    }
    for f in &stale {
        h.handle(f, &mut output);
    }
    assert_eq!(units(&mut output), []);
    assert_eq!(h.tick(Duration::from_secs(200), &mut output), 0);
    assert_eq!(units(&mut output), []);
    let s = report.snapshot().unwrap();
    assert_eq!((s.timed_out, s.discarded_incomplete), (1, 1));
    assert!(!h.pending());
}

#[test]
fn a_single_file_image_with_lost_lines_has_no_segment_count_and_is_discarded_at_any_floor() {
    // A one-file image (no segment identification) with lines 5 to 7 lost and filled: it is
    // incomplete, and the share of segments cannot be told, so none is made up.
    let pixels = pattern(32, 32, 4);
    let mut spec = segments(&pixels, 32, 32, 1, 300, T1).remove(0);
    spec.segment = None;
    let mut file = spec.file();
    let header = file.content().len() - 32 * 32;
    for b in &mut file.decompressed.as_mut().unwrap()[header + 5 * 32..header + 8 * 32] {
        *b = 0;
    }
    let lost = header + 5 * 32..header + 8 * 32;
    file.filled = vec![lost];
    file.complete = false;
    for floor in [100, 85, 1] {
        let (mut h, report) = discarding_below(Some(floor));
        let found = run(&mut h, std::slice::from_ref(&file));
        assert_eq!(found, [], "floor {floor}");
        assert_eq!(
            report.snapshot().unwrap().discarded_incomplete,
            1,
            "floor {floor}"
        );
        let note = &h.notes().drain()[0];
        assert_eq!((note.segments_received, note.segments_total), (None, None));
    }
}

#[test]
fn the_notes_are_bounded_and_the_counter_still_counts_every_image() {
    let (mut h, report) = discarding_below(Some(100));
    let total = MAX_DISCARD_NOTES + 5;
    for n in 0..total {
        let mut files = segments(&pattern(16, 16, 2), 16, 16, 2, 400 + n as u16, T1);
        files.remove(1);
        let files: Vec<ReconstructedFile> = files.iter().map(Spec::file).collect();
        let _ = run(&mut h, &files);
    }
    assert_eq!(
        report.snapshot().unwrap().discarded_incomplete,
        total as u64
    );
    assert_eq!(h.notes().drain().len(), MAX_DISCARD_NOTES);
}

#[test]
fn the_original_files_follow_their_own_choice_and_not_the_discard() {
    // The original LRIT files are forwarded as each segment arrives, before it is known whether
    // the image will be whole; whether they are stored is storage.keepOriginalImageFiles.
    let mut h = handler(ImageLimits::default()).0;
    h.set_selection(Selection::EVERYTHING.discarding_incomplete_below(Some(100)));
    let found = run(&mut h, &sixteen_segments_without(&[5, 6]));
    assert_eq!(images(&found), []);
    assert_eq!(
        found.iter().filter(|u| u.kind() == "lrit-image").count(),
        14,
        "the 14 originals received"
    );
}
