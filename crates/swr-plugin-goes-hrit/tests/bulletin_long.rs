// SPDX-License-Identifier: GPL-3.0-or-later

//! Weather bulletin classification on the 847 real bulletins of `goes19-hrit-emwin-long` (task 216).
//!
//! The 912 EMWIN LRIT files of the external `emwin-lrit.tar` go through the EMWIN handler's
//! `extract`; each of the 847 text products goes through `bulletin::parse`. The totals must match
//! the independent count of `tests/data/goes-hrit/tools/bulletin-counts.py` (regular expressions
//! over the whole text, written separately), and the bulletins that are not fully parsed are
//! listed and explained in `docs/protocols/weather-bulletins.md`. External data only:
//!
//! ```text
//! cargo test -p swr-plugin-goes-hrit --release --test bulletin_long -- --ignored --nocapture
//! ```

#![allow(clippy::unwrap_used, clippy::panic, clippy::print_stdout)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use swr_plugin_goes_hrit::bulletin::{BulletinFormat, parse};
use swr_plugin_goes_hrit::emwin::{EmwinKind, EmwinLimits, extract};
use swr_plugin_goes_hrit::lrit::{ProductKind, ReconstructedFile};

const SET: &str = "tests/data/goes-hrit/goes19-hrit-emwin-long";

/// Totals of `bulletin-counts.py` on `emwin-lrit.tar` (run 2026-12-23).
const BULLETINS: usize = 847;
const NWS: usize = 807;
const UGC_STRINGS: usize = 3967;
const UGC_NUMBERS: usize = 12873;
const UGC_MALFORMED: usize = 3;
const VTEC_STRINGS: usize = 15;
const POLYGONS: usize = 0;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn tar_members(bytes: &[u8]) -> Vec<(String, &[u8])> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos + 512 <= bytes.len() && bytes[pos] != 0 {
        let name_end = bytes[pos..pos + 100]
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(100);
        let name = String::from_utf8_lossy(&bytes[pos..pos + name_end]).into_owned();
        let size_text = String::from_utf8_lossy(&bytes[pos + 124..pos + 135]).into_owned();
        let size =
            usize::from_str_radix(size_text.trim_matches(|c| c == ' ' || c == '\0'), 8).unwrap();
        out.push((name, &bytes[pos + 512..pos + 512 + size]));
        pos += 512 + size.div_ceil(512) * 512;
    }
    out
}

fn reconstructed(name: &str, bytes: Vec<u8>) -> ReconstructedFile {
    ReconstructedFile {
        channel: 20,
        apid: 0,
        file_counter: 1,
        bytes,
        decompressed: None,
        compressed: false,
        kind: ProductKind::Emwin,
        name: name.to_owned(),
        complete: true,
        missing: Vec::new(),
        filled: Vec::new(),
        first_time: None,
        last_time: Some(Duration::from_secs(1)),
    }
}

#[test]
#[ignore = "external-data: goes19-hrit-emwin-long"]
fn ext_the_847_real_bulletins_match_the_independent_count() {
    let tar_path = root().join(SET).join("external/emwin-lrit.tar");
    assert!(
        tar_path.is_file(),
        "Not executed: {} is absent; regenerate it with tools/build-image-sets.py",
        tar_path.display()
    );
    let tar = std::fs::read(&tar_path).unwrap();
    let limits = EmwinLimits::default();
    let (mut bulletins, mut nws, mut ugc_strings, mut ugc_numbers) = (0, 0, 0, 0);
    let (mut vtec, mut polygons, mut not_parsed, mut with_unparsed) = (0, 0, 0, 0);
    let mut classes: BTreeMap<&str, usize> = BTreeMap::new();
    let mut unparsed_lines = Vec::new();
    for (name, bytes) in tar_members(&tar) {
        let name = name.rsplit('/').next().unwrap().to_owned();
        let x = extract(&reconstructed(&name, bytes.to_vec()), &limits);
        for p in &x.products {
            if p.kind != EmwinKind::Text {
                continue;
            }
            let b = parse(&p.product.bytes);
            bulletins += 1;
            assert!(b.heading.is_some(), "{}: no heading", p.product.name);
            *classes.entry(b.class.name()).or_default() += 1;
            assert!(!b.retention_keys.is_empty(), "{}", p.product.name);
            if b.format == BulletinFormat::NotParsed {
                not_parsed += 1;
                println!(
                    "not parsed: {} ({})",
                    p.product.name,
                    b.not_parsed_reason.unwrap()
                );
                continue;
            }
            nws += 1;
            ugc_strings += b.ugc().count();
            ugc_numbers += b
                .ugc()
                .flat_map(|u| &u.groups)
                .map(swr_plugin_goes_hrit::bulletin::UgcGroup::count)
                .sum::<usize>();
            vtec += b.vtec().count();
            polygons += b.polygons().count();
            if !b.unparsed.is_empty() {
                with_unparsed += 1;
                for u in &b.unparsed {
                    unparsed_lines.push(format!(
                        "{}: {} {:?} ({})",
                        p.product.name, u.line, u.text, u.reason
                    ));
                }
            }
        }
    }
    println!("classes {classes:?}");
    println!(
        "bulletins {bulletins}, NWS {nws}, not parsed {not_parsed}, with unparsed lines {with_unparsed}"
    );
    println!("ugc strings {ugc_strings}, numbers {ugc_numbers}, vtec {vtec}, polygons {polygons}");
    for l in &unparsed_lines {
        println!("unparsed line: {l}");
    }
    assert_eq!(bulletins, BULLETINS);
    assert_eq!(nws, NWS);
    assert_eq!(ugc_strings, UGC_STRINGS);
    assert_eq!(ugc_numbers, UGC_NUMBERS);
    assert_eq!(vtec, VTEC_STRINGS);
    assert_eq!(polygons, POLYGONS);
    // The malformed UGC strings are the unparsed lines (nothing else is expected to be listed).
    assert_eq!(unparsed_lines.len(), UGC_MALFORMED, "{unparsed_lines:#?}");
}
