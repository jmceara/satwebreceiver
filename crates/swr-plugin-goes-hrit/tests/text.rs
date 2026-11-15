// SPDX-License-Identifier: GPL-3.0-or-later

//! The text handler and the raw delivery of the kinds without a documented format (task 169).
//!
//! The reference recording (`goes19-hrit-lrit-nominal`) carries no GTS, text or administrative
//! file — only 30 EMWIN files and 14 DCS files — so the text cases below run on **synthetic**
//! LRIT files built in this test (labelled as such in the module document); what the reference data
//! can verify is verified: its 44 files are each claimed by exactly one handler. Cases: the rendition
//! (line ends, control characters, invalid octets, empty, oversize), the identifying headers and
//! the time stamp, hostile names and values, incomplete and damaged files, the output, the
//! unhandled kinds delivered raw, the whole stage with every handler registered, and arbitrary
//! input never panics.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::print_stdout
)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use proptest::prelude::*;
use swr_core::{
    FileUnit, FrameUnit, PacketUnit, PerformanceProfile, ProfileId, SelectionReason, Unit,
};
use swr_decoder::lrit::TimeStamp;
use swr_decoder::packet::{Crc16, PacketHeader};
use swr_plugin::{BuildContext, Output, Stage, StageFactory, resolve};
use swr_plugin_goes_hrit::emwin::{EmwinHandler, EmwinLimits, EmwinReport};
use swr_plugin_goes_hrit::file_reconstruction::{FileReconstructionFactory, FileReport};
use swr_plugin_goes_hrit::frame_decoding::{FrameDecodingFactory, FrameReport};
use swr_plugin_goes_hrit::lrit::{ProductHandler, ProductKind, ReconstructedFile};
use swr_plugin_goes_hrit::packet_reconstruction::{PacketReconstructionFactory, PacketReport};
use swr_plugin_goes_hrit::product::{ProductStatus, RECORD_KIND};
use swr_plugin_goes_hrit::protocol::{
    CRC_INITIAL, CRC_POLYNOMIAL, HritSignal, SYMBOL_RATE, VCDU_OCTETS,
};
use swr_plugin_goes_hrit::text::{
    Extraction, RENDITION_KIND, TextHandler, TextKind, TextLimits, TextReport, extract, render,
    text_kind, time_stamp_rfc3339,
};
use swr_plugin_goes_hrit::unhandled::{
    REASON, UnhandledHandler, UnhandledReport, deliver as deliver_raw,
};

const VCDU_SET: &str = "tests/data/goes-hrit/goes19-hrit-vcdu-nominal";

// ---- Synthetic files. ----

/// An LRIT file: primary header, optional NOAA header (product id), annotation, time stamp
/// (days, milliseconds), ancillary text, then the data field. Synthetic.
fn lrit_file(
    file_type: u8,
    product: Option<u16>,
    annotation: Option<&str>,
    stamp: Option<(u16, u32)>,
    ancillary: Option<&str>,
    data: &[u8],
) -> Vec<u8> {
    let mut records = Vec::new();
    if let Some(id) = product {
        records.extend_from_slice(&[129, 0, 14]);
        records.extend_from_slice(b"NOAA");
        records.extend_from_slice(&id.to_be_bytes());
        records.extend_from_slice(&[0, 0, 0, 0, 0]);
    }
    if let Some(a) = annotation {
        records.extend_from_slice(&[4]);
        records.extend_from_slice(&((3 + a.len()) as u16).to_be_bytes());
        records.extend_from_slice(a.as_bytes());
    }
    if let Some((days, ms)) = stamp {
        records.extend_from_slice(&[5, 0, 10, 0x40]);
        records.extend_from_slice(&days.to_be_bytes());
        records.extend_from_slice(&ms.to_be_bytes());
    }
    if let Some(a) = ancillary {
        records.extend_from_slice(&[6]);
        records.extend_from_slice(&((3 + a.len()) as u16).to_be_bytes());
        records.extend_from_slice(a.as_bytes());
    }
    let mut f = vec![0, 0, 16, file_type];
    f.extend_from_slice(&((16 + records.len()) as u32).to_be_bytes());
    f.extend_from_slice(&((data.len() * 8) as u64).to_be_bytes());
    f.extend_from_slice(&records);
    f.extend_from_slice(data);
    f
}

fn reconstructed(kind: ProductKind, name: &str, bytes: Vec<u8>) -> ReconstructedFile {
    ReconstructedFile {
        channel: 9,
        apid: 300,
        file_counter: 7,
        bytes,
        decompressed: None,
        compressed: false,
        kind,
        name: name.to_owned(),
        complete: true,
        missing: Vec::new(),
        filled: Vec::new(),
        first_time: None,
        last_time: None,
    }
}

fn text_file(name: &str, bytes: Vec<u8>) -> ReconstructedFile {
    reconstructed(ProductKind::Text, name, bytes)
}

const BULLETIN: &[u8] = b"FXUS62 KRAH 111500\r\nAREA FORECAST DISCUSSION\r\nSYNTHETIC TEXT\r\n";

fn nws_file() -> ReconstructedFile {
    text_file(
        "NWS-TEXT-001.lrit",
        lrit_file(2, Some(6), Some("NWS-TEXT-001.lrit"), None, None, BULLETIN),
    )
}

// ---- The rendition. ----

#[test]
fn line_ends_become_line_feeds_and_nothing_else_is_dropped() {
    let r = render(b"A\r\nB\rC\nD\tE");
    assert_eq!(r.text, "A\nB\nC\nD\tE");
    assert_eq!((r.lines, r.controls, r.replaced), (4, 0, 0));
    assert_eq!(render(b"line\n").lines, 1);
    assert_eq!(render(b"\r\n\r\n").text, "\n\n");
    // A lone CR before a LF in the next position is one break; CR CR LF is two.
    assert_eq!(render(b"\r\r\n").text, "\n\n");
}

/// Task 210: the real administrative message is UTF-8 (en dashes `E2 80 93`); valid sequences are
/// decoded, invalid and truncated ones replaced, C1 controls and bidirectional formatting characters
/// neutralized.
#[test]
fn valid_utf8_is_decoded_and_hazards_neutralized() {
    let r = render("Band 8 \u{2013} Mid-Level".as_bytes());
    assert_eq!(r.text, "Band 8 \u{2013} Mid-Level");
    assert_eq!((r.controls, r.replaced), (0, 0));
    // A truncated sequence, a lone continuation octet, an overlong encoding: each octet replaced.
    let r = render(b"a\xe2\x80b\x80c\xc0\xafd");
    assert_eq!(r.text, "a\u{fffd}\u{fffd}b\u{fffd}c\u{fffd}\u{fffd}d");
    assert_eq!((r.controls, r.replaced), (0, 5));
    // C1 control U+0085, right-to-left override U+202E, byte order mark U+FEFF.
    let r = render("x\u{85}y\u{202e}z\u{feff}".as_bytes());
    assert_eq!(r.text, "x\u{fffd}y\u{fffd}z\u{fffd}");
    assert_eq!((r.controls, r.replaced), (3, 0));
    // CR LF after a multi-octet character stays one line end.
    let r = render("\u{e9}\r\n\u{e9}".as_bytes());
    assert_eq!((r.text.as_str(), r.lines), ("\u{e9}\n\u{e9}", 2));
}

#[test]
fn control_characters_are_neutralized_and_invalid_octets_replaced_visibly() {
    let r = render(&[0x01, b'X', 0x7f, 0x80, 0xff, 0x1b, 0x00]);
    assert_eq!(r.text, "\u{2401}X\u{2421}\u{fffd}\u{fffd}\u{241b}\u{2400}");
    assert_eq!((r.controls, r.replaced), (4, 2));
    // No control character other than the line feed and the tab survives.
    assert!(r.text.chars().all(|c| !c.is_control()));
    let empty = render(b"");
    assert_eq!((empty.text.as_str(), empty.lines), ("", 0));
}

#[test]
fn the_time_stamp_is_read_as_utc_from_the_1958_epoch() {
    let at = |days, milliseconds| {
        time_stamp_rfc3339(&TimeStamp {
            preamble: 0x40,
            days,
            milliseconds,
        })
    };
    assert_eq!(at(0, 0).as_deref(), Some("1958-01-01T00:00:00.000Z"));
    assert_eq!(at(4_383, 0).as_deref(), Some("1970-01-01T00:00:00.000Z"));
    assert_eq!(
        at(25_153, 45_296_789).as_deref(),
        Some("2026-11-13T12:34:56.789Z")
    );
    // A leap day.
    assert_eq!(
        at(25_626, 86_399_999).as_deref(),
        Some("2028-02-29T23:59:59.999Z")
    );
    assert_eq!(at(0, 86_400_000), None);
}

// ---- Kinds. ----

#[test]
fn the_kind_comes_from_the_identifying_headers() {
    use TextKind::{Admin, Gts, Nws};
    for (file_type, product, annotation, want) in [
        (1, None, None, Gts),
        (1, Some(6), Some("NWS"), Gts),
        (2, Some(6), None, Nws),
        (2, Some(9), None, Nws),
        (2, Some(1), Some("NWSTEXT"), Nws),
        (2, Some(1), Some("OTHER"), Admin),
        (2, Some(1), None, Admin),
        (2, None, Some("NWS"), Admin),
        (2, Some(77), Some("NWS"), Admin),
        (2, None, None, Admin),
    ] {
        assert_eq!(
            text_kind(file_type, product, annotation),
            want,
            "{file_type} {product:?} {annotation:?}"
        );
    }
}

// ---- Products. ----

#[test]
fn a_message_leaves_as_its_original_bytes_and_a_rendition_with_metadata() {
    let file = text_file(
        "NWS-TEXT-001.lrit",
        lrit_file(
            2,
            Some(6),
            Some("NWS-TEXT-001.lrit"),
            Some((25_153, 45_296_789)),
            Some("ancillary note"),
            BULLETIN,
        ),
    );
    let x = extract(&file, &TextLimits::default());
    assert_eq!(x.kind, Some(TextKind::Nws));
    let [original, rendition] = x.products.as_slice() else {
        panic!("{:?}", x.products);
    };
    // The original bytes are the data field, untouched.
    assert_eq!(original.product.bytes, BULLETIN);
    assert_eq!(original.product.kind, "text-nws");
    assert_eq!(original.product.name, "NWS-TEXT-001.raw");
    assert_eq!(original.product.status, ProductStatus::Complete);
    // The rendition is the decoded text.
    assert_eq!(
        String::from_utf8(rendition.product.bytes.clone()).unwrap(),
        "FXUS62 KRAH 111500\nAREA FORECAST DISCUSSION\nSYNTHETIC TEXT\n"
    );
    assert_eq!(
        (rendition.product.kind.as_str(), rendition.kind),
        (RENDITION_KIND, None)
    );
    assert_eq!(rendition.product.name, "NWS-TEXT-001.txt");

    let record = original.product.record.encode();
    let get = |key: &str| original.product.record.get(key).map(str::to_owned);
    assert!(record.starts_with(
        "format=swr-product-record/1\nproduct=NWS-TEXT-001.raw\ntype=text-nws\nstatus=complete\nsize=62\n"
    ));
    for (key, value) in [
        ("source.file", "NWS-TEXT-001.lrit"),
        ("source.channel", "9"),
        ("source.counter", "7"),
        ("text.kind", "nws"),
        ("lrit.file_type", "2"),
        ("noaa.agency", "NOAA"),
        ("noaa.product_id", "6"),
        ("annotation", "NWS-TEXT-001.lrit"),
        ("ancillary", "ancillary note"),
        ("transmitted", "2026-11-13T12:34:56.789Z"),
        ("transmitted.zone", "UTC"),
        ("text.octets", "62"),
        ("text.replaced", "0"),
        ("text.controls", "0"),
        ("text.title", "FXUS62 KRAH 111500"),
        ("text.rendition", "NWS-TEXT-001.txt"),
    ] {
        assert_eq!(get(key).as_deref(), Some(value), "{key} in {record}");
    }
    let derived = rendition.product.record.encode();
    for line in [
        "rendition.of=NWS-TEXT-001.raw",
        "rendition.source_encoding=UTF-8",
        "rendition.lines=3",
        "rendition.replaced=0",
    ] {
        assert!(derived.lines().any(|l| l == line), "{line} in {derived}");
    }
    assert!(derived.contains("rendition.format=text/plain; charset=UTF-8; never markup"));
}

#[test]
fn invalid_octets_and_controls_are_counted_and_the_original_is_kept() {
    let data = b"START\x01 caf\xe9 \x7f\x80 END\r\n";
    let file = text_file(
        "ADMIN.lrit",
        lrit_file(2, Some(77), Some("ADMIN.lrit"), None, None, data),
    );
    let x = extract(&file, &TextLimits::default());
    assert_eq!(x.kind, Some(TextKind::Admin));
    assert_eq!((x.replaced, x.controls), (2, 2));
    assert_eq!(x.products[0].product.bytes, data);
    let text = String::from_utf8(x.products[1].product.bytes.clone()).unwrap();
    assert_eq!(text, "START\u{2401} caf\u{fffd} \u{2421}\u{fffd} END\n");
    assert_eq!(x.products[0].product.record.get("text.replaced"), Some("2"));
    assert_eq!(x.products[0].product.record.get("text.controls"), Some("2"));
}

#[test]
fn a_gts_message_keeps_its_framing_octets_in_the_original() {
    let data = b"\x01\r\r\n123 \r\r\nSAUS70 KWBC 111500\r\r\nBODY\r\r\n\x03";
    let file = text_file(
        "GTS.lrit",
        lrit_file(1, None, Some("GTS.lrit"), None, None, data),
    );
    let x = extract(&file, &TextLimits::default());
    assert_eq!(x.kind, Some(TextKind::Gts));
    assert_eq!(x.products[0].product.kind, "text-gts");
    assert_eq!(x.products[0].product.bytes, data.as_slice());
    assert_eq!(x.controls, 2);
}

#[test]
fn names_and_values_from_the_stream_never_become_paths_or_add_record_lines() {
    let hostile = "x\nformat=evil\ntype=text-nws\\..\\..\\a";
    let file = text_file(
        "..\\..\\evil:name?.lrit",
        lrit_file(
            2,
            Some(6),
            Some(hostile),
            None,
            Some(hostile),
            b"ONE\nTWO\n",
        ),
    );
    let x = extract(&file, &TextLimits::default());
    for p in &x.products {
        let name = &p.product.name;
        assert!(
            !name.contains(['/', '\\', ':', '?']) && !name.starts_with('.'),
            "{name}"
        );
        assert!(name.len() <= 255);
        // Every line of the record is `key=value`; none is the injected one.
        let record = p.product.record.encode();
        assert!(record.lines().all(|l| l.contains('=')), "{record}");
        assert!(
            !record
                .lines()
                .any(|l| l == "format=evil" || l == "type=INJECTED"),
            "{record}"
        );
        assert_eq!(
            record.lines().filter(|l| l.starts_with("format=")).count(),
            1
        );
    }
    assert!(
        x.products[0]
            .product
            .record
            .get("annotation")
            .unwrap()
            .contains("\\x0A")
    );
}

#[test]
fn a_long_title_is_cut_and_a_blank_message_has_none() {
    let long = format!("{}\nsecond", "T".repeat(500));
    let x = extract(&nws_with(long.as_bytes()), &TextLimits::default());
    assert_eq!(
        x.products[0]
            .product
            .record
            .get("text.title")
            .unwrap()
            .len(),
        80
    );
    let x = extract(&nws_with(b"\n  \r\n"), &TextLimits::default());
    assert_eq!(x.products[0].product.record.get("text.title"), None);
}

fn nws_with(data: &[u8]) -> ReconstructedFile {
    text_file(
        "NWS-A.lrit",
        lrit_file(2, Some(6), Some("NWS-A.lrit"), None, None, data),
    )
}

#[test]
fn an_empty_message_is_counted_and_nothing_is_delivered() {
    let x = extract(&nws_with(b""), &TextLimits::default());
    assert!(x.empty && x.products.is_empty());
    assert_eq!(x.kind, Some(TextKind::Nws));
}

#[test]
fn an_oversize_message_leaves_as_its_original_bytes_only() {
    let limits = TextLimits { max_octets: 10 };
    let x = extract(&nws_with(b"0123456789"), &limits);
    assert!(!x.oversize && x.products.len() == 2);
    let x = extract(&nws_with(b"0123456789A"), &limits);
    assert!(x.oversize);
    let [only] = x.products.as_slice() else {
        panic!("{:?}", x.products);
    };
    assert_eq!(only.product.bytes, b"0123456789A");
    assert_eq!(only.product.status, ProductStatus::NotExtracted);
    assert_eq!(
        only.product.record.get("reason"),
        Some("message over the size limit")
    );
}

#[test]
fn an_incomplete_message_marks_both_products() {
    let mut file = nws_file();
    file.complete = false;
    file.filled = std::iter::once(0..1).collect();
    let x = extract(&file, &TextLimits::default());
    assert_eq!(x.products.len(), 2);
    for p in &x.products {
        assert_eq!(p.product.status, ProductStatus::Incomplete);
        assert_eq!(p.product.record.get("reason"), Some("file incomplete"));
    }
}

#[test]
fn damaged_headers_leave_the_whole_file_not_extracted() {
    let garbage = vec![0xAA; 40];
    let x = extract(
        &text_file("X.lrit", garbage.clone()),
        &TextLimits::default(),
    );
    assert!(x.damaged);
    let [only] = x.products.as_slice() else {
        panic!("{:?}", x.products);
    };
    assert_eq!(only.product.bytes, garbage);
    assert_eq!(only.product.status, ProductStatus::NotExtracted);
}

// ---- The handler. ----

fn run(
    handler: &mut dyn ProductHandler,
    file: &ReconstructedFile,
    room: usize,
) -> (usize, Vec<FileUnit>) {
    let mut output = Output::with_capacity(room);
    let written = handler.handle(file, &mut output);
    let units = output
        .drain()
        .map(|u| match u {
            Unit::File(f) => f,
            other => panic!("{other:?}"),
        })
        .collect();
    (written, units)
}

#[test]
fn the_handler_writes_each_product_with_its_record_and_counts() {
    let report = Arc::new(TextReport::default());
    let mut handler = TextHandler::new(TextLimits { max_octets: 100 }, Arc::clone(&report));
    assert_eq!(
        (handler.kind(), handler.max_outputs()),
        (ProductKind::Text, 4)
    );
    let (written, units) = run(&mut handler, &nws_file(), 4);
    assert_eq!(written, 4);
    let layout: Vec<(String, String)> = units
        .iter()
        .map(|u| (u.kind().to_owned(), u.name().to_owned()))
        .collect();
    assert_eq!(
        layout,
        [
            ("text-nws", "NWS-TEXT-001.raw"),
            (RECORD_KIND, "NWS-TEXT-001.raw.record"),
            (RENDITION_KIND, "NWS-TEXT-001.txt"),
            (RECORD_KIND, "NWS-TEXT-001.txt.record"),
        ]
        .map(|(a, b)| (a.to_owned(), b.to_owned()))
    );
    assert_eq!(units[0].content(), BULLETIN);
    // Sequence numbers run on.
    let sequence: Vec<u64> = units.iter().map(|u| u.header.sequence).collect();
    assert_eq!(sequence, [0, 1, 2, 3]);

    // Empty, oversize, and a second kind.
    run(&mut handler, &nws_with(b""), 4);
    run(&mut handler, &nws_with(&[b'x'; 101]), 4);
    let gts = text_file("G.lrit", lrit_file(1, None, None, None, None, b"G\x80"));
    run(&mut handler, &gts, 4);
    let status = report.snapshot().unwrap();
    assert_eq!(status.messages, 4);
    assert_eq!(status.by_kind, [3, 1, 0]);
    assert_eq!(
        (status.empty, status.oversize, status.products_rejected),
        (1, 1, 1)
    );
    assert_eq!(status.renditions, 2);
    assert_eq!((status.replaced_octets, status.output_failures), (1, 0));
    assert_eq!(status.products_incomplete, 1);

    handler.reset();
    assert_eq!(report.snapshot().unwrap().messages, 0);
}

#[test]
fn a_full_output_is_counted_and_never_blocks_or_panics() {
    let report = Arc::new(TextReport::default());
    let mut handler = TextHandler::new(TextLimits::default(), Arc::clone(&report));
    let (written, units) = run(&mut handler, &nws_file(), 1);
    assert_eq!((written, units.len()), (0, 0));
    assert_eq!(report.snapshot().unwrap().output_failures, 2);
}

// ---- Kinds delivered raw. ----

#[test]
fn files_of_an_undocumented_kind_leave_raw_with_their_header_metadata() {
    let dcs_bytes = lrit_file(
        130,
        Some(8),
        Some("pH-1-A.lrit"),
        None,
        None,
        b"\x00\x01DCS DATA\xff",
    );
    let dcs = reconstructed(ProductKind::Dcs, "pH-1-A.lrit", dcs_bytes.clone());
    let p = deliver_raw(&dcs);
    assert_eq!(
        (p.name.as_str(), p.kind.as_str()),
        ("pH-1-A.lrit", "unhandled-dcs")
    );
    assert_eq!(p.bytes, dcs_bytes);
    assert_eq!(p.status, ProductStatus::Complete);
    let record = p.record.encode();
    for line in [
        "unhandled.kind=dcs",
        "lrit.file_type=130",
        "lrit.records=0,129,4",
        "noaa.product_id=8",
        "annotation=pH-1-A.lrit",
    ] {
        assert!(record.lines().any(|l| l == line), "{line} in {record}");
    }
    assert_eq!(p.record.get("unhandled.reason"), Some(REASON));

    // Another kind, an unknown record type, an incomplete file and an unparsable one.
    let other = reconstructed(
        ProductKind::Other,
        "key.lrit",
        lrit_file(3, None, None, None, None, b"k"),
    );
    assert_eq!(deliver_raw(&other).kind, "unhandled-other");
    let mut partial = dcs.clone();
    partial.complete = false;
    assert_eq!(deliver_raw(&partial).status, ProductStatus::Incomplete);
    let broken = reconstructed(ProductKind::Other, "b.lrit", vec![1, 2, 3]);
    let p = deliver_raw(&broken);
    assert_eq!(p.bytes, [1, 2, 3]);
    assert_eq!(p.record.get("lrit.headers"), Some("do not parse"));
    // A name too long for a record name is replaced by the transport identifiers.
    let long = reconstructed(ProductKind::Dcs, &"n".repeat(255), dcs_bytes);
    assert_eq!(deliver_raw(&long).name, "vc9-apid300-file7.lrit");
}

#[test]
fn the_unhandled_handler_counts_and_writes_two_units_per_file() {
    let report = Arc::new(UnhandledReport::default());
    let mut handler = UnhandledHandler::new(ProductKind::Dcs, Arc::clone(&report));
    assert_eq!(
        (handler.kind(), handler.max_outputs()),
        (ProductKind::Dcs, 2)
    );
    let dcs = reconstructed(
        ProductKind::Dcs,
        "pH-1-A.lrit",
        lrit_file(130, Some(8), Some("pH-1-A.lrit"), None, None, b"abc"),
    );
    let (written, units) = run(&mut handler, &dcs, 2);
    assert_eq!(written, 2);
    assert_eq!(units[0].kind(), "unhandled-dcs");
    assert_eq!(units[1].kind(), RECORD_KIND);
    assert_eq!(units[0].content(), dcs.bytes.as_slice());
    let status = report.snapshot().unwrap();
    assert_eq!((status.files, status.octets), (1, dcs.bytes.len() as u64));
    run(&mut handler, &dcs, 1);
    assert_eq!(report.snapshot().unwrap().output_failures, 1);
    handler.reset();
    assert_eq!(report.snapshot().unwrap().files, 0);
}

// ---- The stage with every handler. ----

fn build(factory: &dyn StageFactory) -> Box<dyn Stage> {
    let parameters = resolve(factory.parameters(), &BTreeMap::new()).unwrap();
    let profile =
        PerformanceProfile::catalog(ProfileId::RaspberryPi3, SelectionReason::Board, None);
    factory
        .build(
            &parameters,
            &BuildContext {
                profile: &profile,
                input_rate: SYMBOL_RATE,
            },
        )
        .unwrap()
}

fn drive(stage: &mut dyn Stage, inputs: &[Unit]) -> Vec<Unit> {
    let mut output = Output::with_capacity(stage.info().max_outputs_per_input);
    let mut out = Vec::new();
    for u in inputs {
        stage.process(u, &mut output);
        out.extend(output.drain());
    }
    stage.flush(&mut output);
    out.extend(output.drain());
    out
}

/// The reference VCDUs through the frame and packet stages.
fn reference_packets() -> Vec<Unit> {
    let vcdus: Vec<Unit> = std::fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(VCDU_SET)
            .join("input/vcdu.raw"),
    )
    .unwrap()
    .chunks(VCDU_OCTETS)
    .map(|v| {
        let mut f = FrameUnit::with_bound(VCDU_OCTETS).unwrap();
        f.set(v).unwrap();
        f.corrected = Some(true);
        Unit::Frame(f)
    })
    .collect();
    let mut frames = build(&FrameDecodingFactory::new(
        &HritSignal::GOES_R,
        Arc::new(FrameReport::default()),
    ));
    let mut packets = build(&PacketReconstructionFactory::new(
        &HritSignal::GOES_R,
        Arc::new(PacketReport::default()),
    ));
    let frames = drive(frames.as_mut(), &vcdus);
    drive(packets.as_mut(), &frames)
}

/// The packets of `file` (transport header, segments of 500 octets, CRC) on APID `apid`.
fn packetize(file: &[u8], apid: u16, count: &mut u16, counter: u16) -> Vec<Unit> {
    let mut transport = counter.to_be_bytes().to_vec();
    transport.extend_from_slice(&((file.len() * 8) as u64).to_be_bytes());
    transport.extend_from_slice(file);
    let pieces: Vec<&[u8]> = transport.chunks(500).collect();
    let crc = Crc16::new(CRC_POLYNOMIAL, CRC_INITIAL);
    pieces
        .iter()
        .enumerate()
        .map(|(i, piece)| {
            let flags = match (i == 0, i == pieces.len() - 1) {
                (true, true) => 3,
                (true, false) => 1,
                (false, true) => 2,
                (false, false) => 0,
            };
            let mut bytes = PacketHeader {
                apid,
                sequence_flags: flags,
                sequence_count: *count,
                data_length: (piece.len() + 1) as u16,
                ..PacketHeader::default()
            }
            .to_bytes()
            .to_vec();
            *count = (*count + 1) & 0x3FFF;
            bytes.extend_from_slice(piece);
            bytes.extend_from_slice(&crc.compute(piece).to_be_bytes());
            let mut unit = PacketUnit::with_bound(bytes.len()).unwrap();
            unit.extend(&bytes).unwrap();
            unit.channel = 9;
            unit.application = u32::from(apid);
            Unit::Packet(unit)
        })
        .collect()
}

/// The synthetic files that join the reference set: NWS text, GTS, administrative (with an invalid
/// octet and a time stamp), DCS, a file of another kind and an image (no handler yet, task 085).
fn synthetic_files() -> [Vec<u8>; 6] {
    [
        lrit_file(
            2,
            Some(6),
            Some("NWS-ONE.lrit"),
            None,
            None,
            &BULLETIN.repeat(30),
        ),
        lrit_file(
            1,
            None,
            Some("GTS-ONE.lrit"),
            None,
            None,
            b"\x01GTS\r\r\n\x03",
        ),
        lrit_file(
            2,
            Some(77),
            Some("ADMIN-ONE.lrit"),
            Some((25_153, 1)),
            None,
            b"bad \xe9 octet",
        ),
        lrit_file(130, Some(8), Some("pH-SYNTH-A.lrit"), None, None, b"dcs"),
        lrit_file(3, None, Some("KEY-ONE.lrit"), None, None, b"key"),
        // An image: no handler yet (task 085), delivered as received and counted unhandled.
        lrit_file(0, Some(16), Some("IMG.lrit"), None, None, &[0; 8]),
    ]
}

/// Every file of the reference set is claimed by exactly one handler, or counted as unhandled; the
/// synthetic text, DCS, other-kind and image files join them.
#[test]
fn every_reconstructed_file_is_claimed_by_one_handler_or_counted_unhandled() {
    let files = Arc::new(FileReport::default());
    let emwin = Arc::new(EmwinReport::default());
    let text = Arc::new(TextReport::default());
    let dcs = Arc::new(UnhandledReport::default());
    let other = Arc::new(UnhandledReport::default());
    let factory = FileReconstructionFactory::new(Arc::clone(&files))
        .with_handler(EmwinHandler::builder(
            EmwinLimits::default(),
            Arc::clone(&emwin),
        ))
        .with_handler(TextHandler::builder(
            TextLimits::default(),
            Arc::clone(&text),
        ))
        .with_handler(UnhandledHandler::builder(
            ProductKind::Dcs,
            Arc::clone(&dcs),
        ))
        .with_handler(UnhandledHandler::builder(
            ProductKind::Other,
            Arc::clone(&other),
        ));
    let mut stage = build(&factory);

    let mut inputs = reference_packets();
    let mut count = 0;
    let synthetic = synthetic_files();
    for (i, file) in synthetic.iter().enumerate() {
        inputs.extend(packetize(file, 300 + i as u16, &mut count, i as u16));
    }
    let out = drive(stage.as_mut(), &inputs);

    let status = files.snapshot().unwrap();
    let total = status.files_reconstructed + status.files_recovered;
    assert_eq!(total, 44 + 6);
    // Per kind: image, EMWIN, text, DCS, other.
    assert_eq!(status.by_kind, [1, 30, 3, 15, 1]);
    assert_eq!(status.unhandled, [1, 0, 0, 0, 0]);
    // Each file is claimed once.
    let claimed = emwin.snapshot().unwrap().files
        + text.snapshot().unwrap().messages
        + dcs.snapshot().unwrap().files
        + other.snapshot().unwrap().files
        + status.unhandled.iter().sum::<u64>();
    assert_eq!(claimed, total);
    assert_eq!(text.snapshot().unwrap().by_kind, [1, 1, 1]);
    assert_eq!(text.snapshot().unwrap().replaced_octets, 1);

    // The units: products come with their record; the image is the one raw LRIT file.
    let units: Vec<FileUnit> = out
        .into_iter()
        .map(|u| match u {
            Unit::File(f) => f,
            other => panic!("{other:?}"),
        })
        .collect();
    let mut by_type = BTreeMap::<String, usize>::new();
    for u in &units {
        *by_type.entry(u.kind().to_owned()).or_default() += 1;
    }
    assert_eq!(
        by_type,
        BTreeMap::from(
            [
                ("emwin-text", 30),
                ("text-nws", 1),
                ("text-gts", 1),
                ("text-admin", 1),
                ("text-rendition", 3),
                ("unhandled-dcs", 15),
                ("unhandled-other", 1),
                ("lrit-image", 1),
                // One record for each product (not for the raw image).
                (RECORD_KIND, 30 + 3 + 3 + 15 + 1),
            ]
            .map(|(k, n)| (k.to_owned(), n))
        )
    );
    // The original bytes of the NWS message are the data field of its file.
    let nws = units.iter().find(|u| u.kind() == "text-nws").unwrap();
    assert_eq!(nws.content(), BULLETIN.repeat(30));
    assert_eq!(nws.name(), "NWS-ONE.raw");
}

// ---- Arbitrary input. ----

fn check(x: &Extraction, data: Option<&[u8]>) {
    assert!(x.products.len() <= 2);
    for p in &x.products {
        let name = &p.product.name;
        assert!(!name.contains(['/', '\\']) && !name.starts_with('.') && name.len() <= 255);
        assert!(p.product.record.encode().lines().all(|l| l.contains('=')));
        if p.kind.is_none() {
            // A rendition is valid UTF-8 and has no control character but the line feed and tab.
            let text = std::str::from_utf8(&p.product.bytes).unwrap();
            assert!(
                text.chars()
                    .all(|c| !c.is_control() || c == '\n' || c == '\t')
            );
        }
    }
    if let (Some(data), Some(original)) = (data, x.products.first())
        && !x.damaged
    {
        assert_eq!(original.product.bytes, data);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn the_rendition_has_at_most_one_character_per_octet_less_the_pairs(data in proptest::collection::vec(any::<u8>(), 0..400)) {
        let r = render(&data);
        let pairs = data.windows(2).filter(|w| w == b"\r\n").count();
        // `\r\r\n` counts one pair (the second CR and the LF), not two: a CR is a break by itself.
        let consumed = data
            .iter()
            .enumerate()
            .filter(|&(i, &b)| b == b'\n' && i > 0 && data[i - 1] == b'\r')
            .count();
        prop_assert_eq!(consumed, pairs);
        // One character per octet when no octet forms a multi-octet UTF-8 sequence; fewer otherwise.
        if data.iter().all(|&b| b < 0x80) {
            prop_assert_eq!(r.text.chars().count(), data.len() - pairs);
        } else {
            prop_assert!(r.text.chars().count() <= data.len() - pairs);
        }
        prop_assert!(r.controls + r.replaced <= data.len() as u64);
    }

    #[test]
    fn arbitrary_data_fields_and_files_never_panic(
        data in proptest::collection::vec(any::<u8>(), 0..2000),
        file_type in prop_oneof![Just(1u8), Just(2u8), any::<u8>()],
        product in proptest::option::of(any::<u16>()),
        annotation in proptest::option::of("[ -~]{0,60}"),
    ) {
        let limits = TextLimits { max_octets: 1500 };
        let wrapped = text_file(
            "ARB.lrit",
            lrit_file(file_type, product, annotation.as_deref(), Some((1, 2)), None, &data),
        );
        check(&extract(&wrapped, &limits), Some(&data));
        check(&extract(&text_file("RAW.lrit", data.clone()), &limits), None);
        let raw = deliver_raw(&reconstructed(ProductKind::Other, "RAW.lrit", data.clone()));
        prop_assert!(raw.record.encode().lines().all(|l| l.contains('=')));
        prop_assert_eq!(raw.bytes, data);
    }
}

/// Reference to keep the kind constants honest: every kind has a stable unit type.
#[test]
fn every_kind_has_a_stable_unit_type() {
    let types: Vec<String> = TextKind::ALL
        .iter()
        .map(|k| format!("text-{}", k.name()))
        .collect();
    assert_eq!(types, ["text-nws", "text-gts", "text-admin"]);
    assert_eq!(TextKind::ALL.map(TextKind::index), [0, 1, 2]);
}
