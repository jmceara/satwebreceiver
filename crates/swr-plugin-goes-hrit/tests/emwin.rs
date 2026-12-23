// SPDX-License-Identifier: GPL-3.0-or-later

//! The EMWIN handler (task 084): the 30 EMWIN files of `goes19-hrit-lrit-nominal` give the products
//! goesproc wrote, name and bytes; the known VCDUs through the frame, packet and file stages with
//! the handler registered give the same product list with their records; error cases (truncated
//! and corrupt archives, each limit, hostile entry names, nested archives, unknown kinds, damaged
//! headers, incomplete files) are delivered raw or refused, and counted; arbitrary input never
//! panics and stays within the limits.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::print_stdout
)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use proptest::prelude::*;
use swr_core::{FrameUnit, PerformanceProfile, ProfileId, SelectionReason, Unit};
use swr_plugin::{BuildContext, Output, Stage, StageFactory, resolve};
use swr_plugin_goes_hrit::emwin::{
    COMPRESSION_ZIP, EmwinHandler, EmwinKind, EmwinLimits, EmwinReport, Extraction, ZipError,
    crc32, extract, parse_name, read_zip,
};
use swr_plugin_goes_hrit::file_reconstruction::{FileReconstructionFactory, FileReport};
use swr_plugin_goes_hrit::frame_decoding::{FrameDecodingFactory, FrameReport};
use swr_plugin_goes_hrit::lrit::{ProductHandler, ProductKind, ReconstructedFile};
use swr_plugin_goes_hrit::packet_reconstruction::{PacketReconstructionFactory, PacketReport};
use swr_plugin_goes_hrit::product::{ProductStatus, RECORD_KIND};
use swr_plugin_goes_hrit::protocol::{HritSignal, SYMBOL_RATE, VCDU_OCTETS};

const VCDU_SET: &str = "tests/data/goes-hrit/goes19-hrit-vcdu-nominal";
const LRIT_SET: &str = "tests/data/goes-hrit/goes19-hrit-lrit-nominal";
const ZIPPED: &str = "A_FNUS55KPUB112339_C_KWIN_20261111233959_382121-3-FWFPUBCO";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read_dir(dir: &str) -> BTreeMap<String, Vec<u8>> {
    std::fs::read_dir(root().join(LRIT_SET).join(dir))
        .unwrap()
        .map(|e| {
            let path = e.unwrap().path();
            (
                path.file_name().unwrap().to_string_lossy().into_owned(),
                std::fs::read(path).unwrap(),
            )
        })
        .collect()
}

/// The EMWIN input files (the DCS files `pH-…` are not EMWIN).
fn emwin_inputs() -> BTreeMap<String, Vec<u8>> {
    read_dir("input/lrit")
        .into_iter()
        .filter(|(name, _)| name.starts_with("A_"))
        .collect()
}

fn expected() -> BTreeMap<String, Vec<u8>> {
    read_dir("expected/emwin")
}

fn reconstructed(name: &str, bytes: Vec<u8>) -> ReconstructedFile {
    ReconstructedFile {
        channel: 22,
        apid: 0,
        file_counter: 7,
        bytes,
        decompressed: None,
        compressed: false,
        kind: ProductKind::Emwin,
        name: name.to_owned(),
        complete: true,
        missing: Vec::new(),
        filled: Vec::new(),
        first_time: Some(Duration::from_millis(1_000)),
        last_time: Some(Duration::from_millis(2_500)),
    }
}

/// An EMWIN LRIT file: primary header, annotation, NOAA header (product 9) and `data`.
fn emwin_file(annotation: &str, file_type: u8, compression: u8, data: &[u8]) -> Vec<u8> {
    let mut records = Vec::new();
    records.extend_from_slice(&[4, 0, (3 + annotation.len()) as u8]);
    records.extend_from_slice(annotation.as_bytes());
    records.extend_from_slice(&[129, 0, 14]);
    records.extend_from_slice(b"NOAA");
    records.extend_from_slice(&[0, 9, 0, 0, 0, 0, compression]);
    let total = 16 + records.len();
    let mut f = vec![0, 0, 16, file_type];
    f.extend_from_slice(&(total as u32).to_be_bytes());
    f.extend_from_slice(&((data.len() * 8) as u64).to_be_bytes());
    f.extend_from_slice(&records);
    f.extend_from_slice(data);
    f
}

/// A ZIP archive of `entries` (name, content, method 0 stored or 8 deflated), with an optional
/// wrong CRC.
fn zip(entries: &[(&[u8], &[u8], u16)], bad_crc: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for &(name, content, method) in entries {
        let packed = if method == 8 {
            miniz_oxide::deflate::compress_to_vec(content, 6)
        } else {
            content.to_vec()
        };
        let crc = crc32(content) ^ u32::from(bad_crc);
        let local = out.len() as u32;
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&[20, 0, 0, 0]);
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(packed.len() as u32).to_le_bytes());
        out.extend_from_slice(&(content.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(name);
        out.extend_from_slice(&packed);
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&[20, 0, 20, 0, 0, 0]);
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&[0; 4]);
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(packed.len() as u32).to_le_bytes());
        central.extend_from_slice(&(content.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&[0; 12]);
        central.extend_from_slice(&local.to_le_bytes());
        central.extend_from_slice(name);
    }
    let offset = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    let n = (entries.len() as u16).to_le_bytes();
    out.extend_from_slice(&n);
    out.extend_from_slice(&n);
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&offset.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out
}

const NAME: &str = "A_FXUS62KRAH112340_C_KWIN_20261111234015_382156-2-AFDRAHNC";

fn zipped_file(archive: &[u8]) -> ReconstructedFile {
    reconstructed(
        &format!("{NAME}.lrit"),
        emwin_file(&format!("{NAME}.lrit"), 2, COMPRESSION_ZIP, archive),
    )
}

fn names(x: &Extraction) -> Vec<(&str, EmwinKind, ProductStatus)> {
    x.products
        .iter()
        .map(|p| (p.product.name.as_str(), p.kind, p.product.status))
        .collect()
}

// ---- Reference data. ----

#[test]
fn the_reference_emwin_files_give_goesproc_products() {
    let inputs = emwin_inputs();
    let expected = expected();
    assert_eq!((inputs.len(), expected.len()), (30, 30));
    let limits = EmwinLimits::default();
    let mut archives = 0;
    for (name, bytes) in inputs {
        let x = extract(&reconstructed(&name, bytes), &limits);
        assert!(x.name_parsed, "{name}");
        assert!(!x.damaged && x.rejected == 0 && x.nested == 0 && x.unsafe_names == 0);
        archives += usize::from(x.archive_read);
        let [p] = x.products.as_slice() else {
            panic!("{name}: {} products", x.products.len());
        };
        let want = expected
            .get(&p.product.name)
            .unwrap_or_else(|| panic!("{} is not an expected product", p.product.name));
        assert_eq!(&p.product.bytes, want, "{}", p.product.name);
        assert_eq!(p.kind, EmwinKind::Text);
        assert_eq!(p.product.kind, "emwin-text");
        assert_eq!(p.product.status, ProductStatus::Complete);
        let r = &p.product.record;
        assert_eq!(r.get("product"), Some(p.product.name.as_str()));
        assert_eq!(r.get("source.file"), Some(name.as_str()));
        assert_eq!(r.get("emwin.originator"), Some("KWIN"));
        assert_eq!(r.get("received.stream_s"), Some("2.500"));
        assert!(r.get("transmitted").unwrap().starts_with("2026-11-11T23:"));
        assert!(r.get("emwin.awips").is_some() && r.get("emwin.priority").is_some());
    }
    assert_eq!(archives, 2);
}

#[test]
fn the_zipped_reference_product_keeps_its_entry_metadata() {
    let bytes = emwin_inputs().remove(&format!("{ZIPPED}.lrit")).unwrap();
    let x = extract(
        &reconstructed(&format!("{ZIPPED}.lrit"), bytes),
        &EmwinLimits::default(),
    );
    let r = &x.products[0].product.record;
    assert_eq!(r.get("emwin.compression"), Some("10"));
    assert_eq!(r.get("emwin.entry.name"), Some(&*format!("{ZIPPED}.TXT")));
    assert_eq!(r.get("emwin.entry.method"), Some("8"));
    assert_eq!(r.get("emwin.entry.crc32"), Some("1c71ee8b"));
    assert_eq!(r.get("emwin.sequence"), Some("382121"));
    assert_eq!(r.get("emwin.priority"), Some("3"));
    assert_eq!(r.get("emwin.ttaaii"), Some("FNUS55"));
    assert_eq!(r.get("emwin.cccc"), Some("KPUB"));
    assert_eq!(r.get("transmitted"), Some("2026-11-11T23:39:59Z"));
}

fn build_with(factory: &dyn StageFactory) -> Box<dyn Stage> {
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

#[test]
fn reference_packets_through_the_file_stage_give_the_product_list() {
    let vcdus: Vec<Unit> = std::fs::read(root().join(VCDU_SET).join("input/vcdu.raw"))
        .unwrap()
        .chunks(VCDU_OCTETS)
        .map(|v| {
            let mut f = FrameUnit::with_bound(VCDU_OCTETS).unwrap();
            f.set(v).unwrap();
            f.corrected = Some(true);
            Unit::Frame(f)
        })
        .collect();
    let frames = drive(
        build_with(&FrameDecodingFactory::new(
            &HritSignal::GOES_R,
            Arc::new(FrameReport::default()),
        ))
        .as_mut(),
        &vcdus,
    );
    let packets = drive(
        build_with(&PacketReconstructionFactory::new(
            &HritSignal::GOES_R,
            Arc::new(PacketReport::default()),
        ))
        .as_mut(),
        &frames,
    );
    let emwin = Arc::new(EmwinReport::default());
    let files = Arc::new(FileReport::default());
    let factory = FileReconstructionFactory::new(Arc::clone(&files)).with_handler(
        EmwinHandler::builder(EmwinLimits::default(), Arc::clone(&emwin)),
    );
    let out = drive(build_with(&factory).as_mut(), &packets);
    let expected = expected();
    let mut products = BTreeMap::new();
    let mut records = 0;
    let mut dcs = 0;
    let mut previous: Option<String> = None;
    for unit in out {
        let Unit::File(f) = unit else {
            panic!("not a file")
        };
        match f.kind() {
            "lrit-dcs" => dcs += 1,
            "emwin-text" => {
                assert!(f.complete);
                previous = Some(f.name().to_owned());
                products.insert(f.name().to_owned(), f.content().to_vec());
            }
            RECORD_KIND => {
                // Each record follows its product.
                let product = previous.take().unwrap();
                assert_eq!(f.name(), format!("{product}.record"));
                let text = std::str::from_utf8(f.content()).unwrap();
                assert!(text.starts_with("format=swr-product-record/1\n"));
                assert!(text.contains(&format!("product={product}\n")));
                assert!(text.contains("status=complete\n"));
                records += 1;
            }
            other => panic!("unexpected unit type {other}"),
        }
    }
    assert_eq!((products.len(), records, dcs), (30, 30, 14));
    assert_eq!(products, expected);
    let status = emwin.snapshot().unwrap();
    println!("emwin: {status:?}");
    assert_eq!(status.files, 30);
    assert_eq!(status.archives, 2);
    assert_eq!(status.products, [30, 0, 0]);
    assert_eq!(
        (
            status.products_rejected,
            status.damaged_files,
            status.unparsed_names,
            status.output_failures
        ),
        (0, 0, 0, 0)
    );
    assert_eq!(
        files.snapshot().unwrap().unhandled[ProductKind::Emwin.index()],
        0
    );
}

// ---- Names. ----

#[test]
fn names_follow_the_nws_convention() {
    let a = parse_name("A_WFUS54KBMX260104_C_KWIN_20160126010535_000179-1-TORBMXAL.TXT").unwrap();
    assert_eq!(a.pflag, 'A');
    let h = a.heading.unwrap();
    assert_eq!(
        (h.ttaaii.as_str(), h.cccc.as_str(), h.yygggg.as_str()),
        ("WFUS54", "KBMX", "260104")
    );
    assert_eq!(h.bbb, None);
    assert_eq!(
        (a.sequence, a.priority, a.awips.as_deref()),
        (Some(179), Some(1), Some("TORBMXAL"))
    );
    assert_eq!(a.created.rfc3339(), "2016-01-26T01:05:35Z");
    let bbb =
        parse_name("A_FXUS65KABQ121804AAB_C_KWIN_20160112180901_008996-2-AFDABQNM.TXT").unwrap();
    assert_eq!(bbb.heading.unwrap().bbb.as_deref(), Some("AAB"));
    let z = parse_name("Z_QATA00KWBC221605_C_KWIN_20160122161502_000542-3-RADGRTLK.GIF").unwrap();
    assert_eq!((z.pflag, z.heading, z.priority), ('Z', None, Some(3)));
    // E1's own example b has a 12-digit time stamp; the field is fixed at 14 digits.
    assert!(
        parse_name("A_FXUS65KABQ121804AAB_C_KWIN_201601121809_008996-2-AFDABQNM.TXT").is_none()
    );
    for bad in [
        "",
        "B_FXUS65KABQ121804_C_KWIN_20160112180901_008996-2-AFDABQNM.TXT",
        "A_FXUS65KABQ121804_X_KWIN_20160112180901_008996-2-AFDABQNM.TXT",
        "A_FXUS65KABQ121804_C_KWIN_20161312180901_008996-2-AFDABQNM.TXT",
        "A_FX/S65KABQ121804_C_KWIN_20160112180901",
    ] {
        assert!(parse_name(bad).is_none(), "{bad}");
    }
    // Optional parts that do not parse are absent, never invented.
    let partial = parse_name("A_FXUS65KABQ121804_C_KWIN_20160112180901_08996-9-AFD.TXT").unwrap();
    assert_eq!(
        (partial.sequence, partial.priority, partial.awips),
        (None, None, None)
    );
}

// ---- Error cases. ----

#[test]
fn a_truncated_archive_is_delivered_raw_and_counted() {
    let original = emwin_inputs().remove(&format!("{ZIPPED}.lrit")).unwrap();
    let archive = &original[original.len() - 5966..];
    for keep in [0, 10, 100, archive.len() / 2, archive.len() - 1] {
        let x = extract(&zipped_file(&archive[..keep]), &EmwinLimits::default());
        assert!(x.damaged, "{keep}");
        assert_eq!(x.rejected, 1);
        assert_eq!(
            names(&x),
            [(
                &*format!("{NAME}.ZIS"),
                EmwinKind::Unknown,
                ProductStatus::NotExtracted
            )]
        );
        assert_eq!(x.products[0].product.bytes, &archive[..keep]);
        assert_eq!(
            x.products[0].product.record.get("reason"),
            Some(ZipError::NoEndRecord.reason())
        );
    }
}

#[test]
fn corrupt_archives_are_refused_entry_by_entry() {
    let text = b"FXUS62 KRAH 112340\r\r\nAFDRAH\r\r\n".repeat(50);
    // Damaged DEFLATE data.
    let mut archive = zip(&[(b"A.TXT", &text, 8)], false);
    archive[40] ^= 0xFF;
    archive[41] ^= 0xFF;
    let x = extract(&zipped_file(&archive), &EmwinLimits::default());
    assert!(x.archive_read && x.rejected == 1);
    let reason = x.products[0]
        .product
        .record
        .get("reason")
        .unwrap()
        .to_owned();
    assert!(
        reason == ZipError::BadData.reason() || reason == ZipError::BadCrc.reason(),
        "{reason}"
    );
    // A wrong CRC-32 with one good entry beside it: the good one is delivered, then the archive raw.
    let archive = zip(&[(b"A.TXT", &text, 0), (b"B.TXT", b"second", 0)], false);
    let mut bad = archive.clone();
    let at = bad.windows(6).position(|w| w == b"second").unwrap();
    bad[at] = b'S';
    let x = extract(&zipped_file(&bad), &EmwinLimits::default());
    assert_eq!(
        names(&x),
        [
            (
                &*format!("{NAME}.TXT"),
                EmwinKind::Text,
                ProductStatus::Complete
            ),
            (
                &*format!("{NAME}.ZIS"),
                EmwinKind::Unknown,
                ProductStatus::NotExtracted
            ),
        ]
    );
    assert_eq!(
        x.products[1].product.record.get("reason"),
        Some(ZipError::BadCrc.reason())
    );
    assert_eq!(
        read_zip(&archive, &EmwinLimits::default()).unwrap().len(),
        2
    );
    // A bad signature, an encrypted entry, an unknown method.
    let mut sig = zip(&[(b"A.TXT", b"x", 0)], false);
    sig[0] = b'Q';
    assert_eq!(
        read_zip(&sig, &EmwinLimits::default()).unwrap()[0].content,
        Err(ZipError::BadSignature)
    );
    let mut enc = zip(&[(b"A.TXT", b"x", 0)], false);
    let cd = enc.len() - 22 - 46 - 5;
    enc[cd + 8] = 1;
    assert_eq!(
        read_zip(&enc, &EmwinLimits::default()).unwrap()[0].content,
        Err(ZipError::Encrypted)
    );
    let mut method = zip(&[(b"A.TXT", b"x", 0)], false);
    method[cd + 10] = 12;
    assert_eq!(
        read_zip(&method, &EmwinLimits::default()).unwrap()[0].content,
        Err(ZipError::UnsupportedMethod)
    );
}

#[test]
fn every_limit_is_enforced_before_expansion() {
    let small = EmwinLimits {
        max_entries: 2,
        max_entry_octets: 1_000,
        max_total_octets: 1_500,
    };
    // Too many entries: the archive is not read.
    let three = zip(
        &[
            (b"A.TXT", b"a", 0),
            (b"B.TXT", b"b", 0),
            (b"C.TXT", b"c", 0),
        ],
        false,
    );
    assert_eq!(read_zip(&three, &small), Err(ZipError::TooManyEntries));
    let x = extract(&zipped_file(&three), &small);
    assert_eq!((x.limit_refusals, x.rejected, x.damaged), (1, 1, false));
    assert_eq!(x.products[0].product.status, ProductStatus::NotExtracted);
    // An entry over the entry limit: refused before inflating, by its declared size.
    let big = vec![b'x'; 1_001];
    let entries = read_zip(&zip(&[(b"A.TXT", &big, 8)], false), &small).unwrap();
    assert_eq!(entries[0].content, Err(ZipError::EntryTooLarge));
    // The total limit: the second entry passes it.
    let part = vec![b'y'; 900];
    let entries = read_zip(
        &zip(&[(b"A.TXT", &part, 8), (b"B.TXT", &part, 8)], false),
        &small,
    )
    .unwrap();
    assert!(entries[0].content.is_ok());
    assert_eq!(entries[1].content, Err(ZipError::TotalTooLarge));
    let x = extract(
        &zipped_file(&zip(&[(b"A.TXT", &part, 8), (b"B.TXT", &part, 8)], false)),
        &small,
    );
    assert_eq!((x.limit_refusals, x.rejected), (1, 1));
    // A bomb that lies about its size: 64 MiB of zeros declared as 100 octets never expands
    // past the declared size.
    let bomb = miniz_oxide::deflate::compress_to_vec(&vec![0; 64 << 20], 10);
    let archive = {
        // A one-entry archive declaring 100 octets, its deflated data replaced by the bomb.
        let mut a = zip(&[(b"A.TXT", &[0; 100], 8)], false);
        let start = 30 + 5;
        let packed_len = a.len() - 22 - 46 - 5 - start;
        a.splice(start..start + packed_len, bomb.iter().copied());
        let delta = bomb.len() - packed_len;
        let cd = a.len() - 22 - 46 - 5;
        a[cd + 20..cd + 24].copy_from_slice(&(bomb.len() as u32).to_le_bytes());
        a[18..22].copy_from_slice(&(bomb.len() as u32).to_le_bytes());
        let eocd = a.len() - 22;
        let offset = u32::from_le_bytes(a[eocd + 16..eocd + 20].try_into().unwrap()) + delta as u32;
        a[eocd + 16..eocd + 20].copy_from_slice(&offset.to_le_bytes());
        a
    };
    let entries = read_zip(&archive, &EmwinLimits::default()).unwrap();
    assert_eq!(entries[0].content, Err(ZipError::BadData));
}

#[test]
fn entry_names_never_become_paths() {
    for hostile in [
        &b"../../etc/passwd.TXT"[..],
        b"dir/sub/x.TXT",
        b"C:\\Windows\\x.TXT",
        b".hidden.TXT",
        b"a\nb.TXT",
        b"..",
        b"",
    ] {
        let x = extract(
            &zipped_file(&zip(&[(hostile, b"text", 0)], false)),
            &EmwinLimits::default(),
        );
        assert_eq!(x.unsafe_names, 1, "{}", String::from_utf8_lossy(hostile));
        let p = &x.products[0].product;
        assert!(
            p.name == format!("{NAME}.TXT") || p.name == format!("{NAME}.BIN"),
            "{}",
            p.name
        );
        assert!(!p.name.contains(['/', '\\']) && !p.name.contains(".."));
        assert_eq!(p.record.get("emwin.entry.name_unsafe"), Some("true"));
        // The stored name is kept as escaped metadata: one line, no raw control character.
        let text = p.record.encode();
        assert!(text.lines().all(|l| l.contains('=')));
        assert!(!text.bytes().any(|b| b < 0x20 && b != b'\n'));
    }
    let x = extract(
        &zipped_file(&zip(&[(b"a\nb.TXT", b"t", 0)], false)),
        &EmwinLimits::default(),
    );
    assert_eq!(
        x.products[0].product.record.get("emwin.entry.name"),
        Some("a\\x0Ab.TXT")
    );
}

#[test]
fn nested_archives_and_unknown_kinds_are_delivered_raw() {
    let inner = zip(&[(b"inner.TXT", b"never expanded", 0)], false);
    let archive = zip(
        &[
            (b"inner.ZIP", &inner, 0),
            (b"renamed.TXT", &inner, 0),
            (b"data.DAT", b"\x00\x01", 0),
            (b"noext", b"z", 0),
            (b"map.PNG", b"\x89PNG\r\n\x1a\n....", 8),
        ],
        false,
    );
    let x = extract(&zipped_file(&archive), &EmwinLimits::default());
    assert_eq!(
        names(&x),
        [
            (
                &*format!("{NAME}.ZIP"),
                EmwinKind::Unknown,
                ProductStatus::Complete
            ),
            (
                &*format!("{NAME}-1.ZIS"),
                EmwinKind::Unknown,
                ProductStatus::Complete
            ),
            (
                &*format!("{NAME}-2.DAT"),
                EmwinKind::Unknown,
                ProductStatus::Complete
            ),
            (
                &*format!("{NAME}-3.BIN"),
                EmwinKind::Unknown,
                ProductStatus::Complete
            ),
            (
                &*format!("{NAME}-4.PNG"),
                EmwinKind::Graphic,
                ProductStatus::Complete
            ),
        ]
    );
    assert_eq!(x.nested, 2);
    assert_eq!(x.products[0].product.bytes, inner);
    // Uncompressed files: a graphic by its signature, an unknown file type, an unknown
    // compression value.
    let gif = extract(
        &reconstructed("g.lrit", emwin_file("g.lrit", 2, 0, b"GIF89a\x01\x00")),
        &EmwinLimits::default(),
    );
    assert_eq!(
        names(&gif),
        [("g.GIF", EmwinKind::Graphic, ProductStatus::Complete)]
    );
    let other = extract(
        &reconstructed("o.lrit", emwin_file("o.lrit", 7, 0, b"bytes")),
        &EmwinLimits::default(),
    );
    assert_eq!(
        names(&other),
        [("o.BIN", EmwinKind::Unknown, ProductStatus::Complete)]
    );
    assert!(!other.name_parsed);
    let method = extract(
        &reconstructed("m.lrit", emwin_file("m.lrit", 2, 5, b"bytes")),
        &EmwinLimits::default(),
    );
    assert_eq!(
        names(&method),
        [("m.BIN", EmwinKind::Unknown, ProductStatus::NotExtracted)]
    );
}

#[test]
fn damaged_and_incomplete_files_are_marked() {
    // Headers that do not parse: the whole file, raw.
    let x = extract(
        &reconstructed("x.lrit", vec![0, 0, 16, 2, 0]),
        &EmwinLimits::default(),
    );
    assert!(x.damaged);
    assert_eq!(
        names(&x),
        [("x.BIN", EmwinKind::Unknown, ProductStatus::NotExtracted)]
    );
    // An incomplete text file: delivered, marked incomplete (text allows a partial product).
    let mut file = reconstructed("t.lrit", emwin_file("t.lrit", 2, 0, b"partial \0\0\0 text"));
    file.complete = false;
    let hole = file.bytes.len() - 8..file.bytes.len() - 5;
    file.filled = Vec::from([hole]);
    let x = extract(&file, &EmwinLimits::default());
    assert_eq!(
        names(&x),
        [("t.TXT", EmwinKind::Text, ProductStatus::Incomplete)]
    );
    assert_eq!(
        x.products[0].product.record.get("reason"),
        Some("file incomplete")
    );
    // An incomplete archive: not expanded.
    let mut file = zipped_file(&zip(&[(b"A.TXT", b"x", 0)], false));
    file.complete = false;
    let x = extract(&file, &EmwinLimits::default());
    assert_eq!(x.products[0].product.status, ProductStatus::NotExtracted);
    assert_eq!(
        x.products[0].product.record.get("reason"),
        Some("archive incomplete")
    );
}

#[test]
fn the_handler_counts_and_emits_pairs() {
    let report = Arc::new(EmwinReport::default());
    let mut handler = EmwinHandler::new(EmwinLimits::default(), Arc::clone(&report));
    assert_eq!(handler.kind(), ProductKind::Emwin);
    let mut output = Output::with_capacity(handler.max_outputs());
    let inputs = [
        zipped_file(&zip(
            &[(b"A.TXT", b"a", 0), (b"B.GIF", b"GIF89a", 0)],
            false,
        )),
        zipped_file(b"garbage"),
        reconstructed("u.lrit", emwin_file("u.lrit", 9, 0, b"?")),
    ];
    let mut units = 0;
    for f in &inputs {
        units += handler.handle(f, &mut output);
    }
    let out: Vec<Unit> = output.drain().collect();
    assert_eq!((units, out.len()), (8, 8));
    let s = report.snapshot().unwrap();
    assert_eq!(s.files, 3);
    assert_eq!(s.products, [1, 1, 2]);
    assert_eq!(
        (
            s.archives,
            s.damaged_files,
            s.products_rejected,
            s.products_incomplete
        ),
        (1, 1, 1, 1)
    );
    assert_eq!(s.unparsed_names, 1);
    // Sequence numbers follow each other across files.
    let seq: Vec<u64> = out.iter().map(|u| u.header().sequence).collect();
    assert_eq!(seq, (0..8).collect::<Vec<_>>());
    handler.reset();
    assert_eq!(report.snapshot().unwrap().files, 0);
}

#[test]
fn the_handler_offers_complete_text_products_to_the_tap_without_waiting() {
    use std::sync::Mutex;
    use std::sync::mpsc::sync_channel;
    use swr_plugin_goes_hrit::emwin::BulletinTap;

    // Nothing is offered without a sink.
    let tap = Arc::new(BulletinTap::new());
    let report = Arc::new(EmwinReport::default());
    let mut handler =
        EmwinHandler::new(EmwinLimits::default(), Arc::clone(&report)).with_tap(Arc::clone(&tap));
    let mut output = Output::with_capacity(handler.max_outputs());
    let text = |n: u8| {
        zipped_file(&zip(
            &[
                (format!("A{n}.TXT").as_bytes(), b"text", 0),
                (b"B.GIF", b"GIF89a", 0),
            ],
            false,
        ))
    };
    handler.handle(&text(0), &mut output);
    // A sink that never waits: a bounded channel nobody reads, so it is full after one product.
    let (tx, _rx) = sync_channel::<(String, Vec<u8>)>(1);
    let refused = Arc::new(Mutex::new(0_u32));
    let counted = Arc::clone(&refused);
    tap.set(Arc::new(move |name, bytes| {
        if tx.try_send((name.to_owned(), bytes.to_vec())).is_err() {
            *counted.lock().unwrap() += 1;
        }
    }));
    for n in 1..=5 {
        handler.handle(&text(n), &mut output);
        output.drain().for_each(drop);
    }
    // Five text products offered (the graphics never are); the first fit, four were refused, and
    // the handler still delivered every product.
    assert_eq!(*refused.lock().unwrap(), 4);
    assert_eq!(report.snapshot().unwrap().products, [5 + 1, 5 + 1, 0]);
}

#[test]
fn text_decoded_for_the_index_only_is_offered_but_never_delivered() {
    use std::sync::Mutex;
    use swr_plugin_goes_hrit::Selection;
    use swr_plugin_goes_hrit::emwin::BulletinTap;
    use swr_plugin_goes_hrit::selection::StoredKind;

    let tap = Arc::new(BulletinTap::new());
    let report = Arc::new(EmwinReport::default());
    let mut handler =
        EmwinHandler::new(EmwinLimits::default(), Arc::clone(&report)).with_tap(Arc::clone(&tap));
    let mut output = Output::with_capacity(handler.max_outputs());
    let file = zipped_file(&zip(
        &[(b"A1.TXT", b"text", 0), (b"B.GIF", b"GIF89a", 0)],
        false,
    ));
    let filed = Arc::new(Mutex::new(0_u32));
    let indexed = Arc::new(Mutex::new(Vec::new()));
    let (f, i) = (Arc::clone(&filed), Arc::clone(&indexed));
    tap.set(Arc::new(move |_, _| *f.lock().unwrap() += 1));

    // Images only, decoding the text: nothing delivered, the text offered to the index sink only.
    handler.set_selection(Selection::IMAGES_ONLY.decoding([StoredKind::EmwinText]));
    // No index sink yet: nothing is offered and nothing is counted.
    assert_eq!(handler.handle(&file, &mut output), 0);
    assert_eq!(report.snapshot().unwrap().text_decoded_only, 0);
    tap.set_index_only(Arc::new(move |name, bytes| {
        i.lock().unwrap().push((name.to_owned(), bytes.to_vec()));
    }));
    assert_eq!(handler.handle(&file, &mut output), 0);
    assert_eq!(output.drain().count(), 0);
    let s = report.snapshot().unwrap();
    assert_eq!(s.products, [0; 3]);
    assert_eq!(s.not_stored, [2, 2, 0]);
    assert_eq!(s.text_decoded_only, 1);
    assert_eq!(indexed.lock().unwrap().len(), 1);
    assert_eq!(indexed.lock().unwrap()[0].1, b"text");
    assert_eq!(*filed.lock().unwrap(), 0);

    // Images only and no decoding: nothing is offered anywhere.
    handler.set_selection(Selection::IMAGES_ONLY);
    assert_eq!(handler.handle(&file, &mut output), 0);
    assert_eq!(indexed.lock().unwrap().len(), 1);

    // The text stored: delivered and offered to the retention sink, not to the index-only one.
    handler.set_selection(Selection::of([StoredKind::EmwinText]).decoding([StoredKind::EmwinText]));
    assert!(handler.handle(&file, &mut output) > 0);
    assert_eq!(*filed.lock().unwrap(), 1);
    assert_eq!(indexed.lock().unwrap().len(), 1);
}

// ---- Arbitrary input. ----

fn check_bounded(x: &Extraction, input: usize, limits: &EmwinLimits) {
    let expanded: usize = x
        .products
        .iter()
        .filter(|p| p.product.status == ProductStatus::Complete)
        .map(|p| p.product.bytes.len())
        .sum();
    // Expanded members within the total limit; raw deliveries are copies of the input.
    assert!(expanded <= limits.max_total_octets.max(input));
    assert!(x.products.len() <= limits.max_entries + 1);
    assert_ne!(x.products.len(), 0);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn arbitrary_archives_never_panic(data in proptest::collection::vec(any::<u8>(), 0..600)) {
        let limits = EmwinLimits { max_entries: 4, max_entry_octets: 4_096, max_total_octets: 8_192 };
        let x = extract(&zipped_file(&data), &limits);
        check_bounded(&x, data.len(), &limits);
        let _ = read_zip(&data, &limits);
    }

    #[test]
    fn mutated_reference_archives_never_panic(
        flips in proptest::collection::vec((0usize..6_000, any::<u8>()), 1..12),
        cut in 0usize..6_000,
    ) {
        let original = emwin_inputs().remove(&format!("{ZIPPED}.lrit")).unwrap();
        let mut archive = original[original.len() - 5966..].to_vec();
        for (at, value) in flips {
            let n = archive.len();
            archive[at % n] ^= value;
        }
        archive.truncate(cut.max(1).min(archive.len()));
        let limits = EmwinLimits::default();
        let x = extract(&zipped_file(&archive), &limits);
        check_bounded(&x, archive.len(), &limits);
    }

    #[test]
    fn arbitrary_files_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
        let x = extract(&reconstructed("f.lrit", bytes.clone()), &EmwinLimits::default());
        prop_assert!(!x.products.is_empty());
        let _ = parse_name(&String::from_utf8_lossy(&bytes));
    }
}
