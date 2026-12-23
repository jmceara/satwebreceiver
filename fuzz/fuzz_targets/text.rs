// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target of the text handler and the raw delivery of undocumented kinds
//! (`swr_plugin_goes_hrit::text` and `::unhandled`, task 169): text from the air is untrusted. The
//! input is used three ways: as the data field of a text file, as a whole LRIT file, and as a file
//! of a kind that is not decoded. Properties: no panic; at most two products; the original bytes
//! are the data field; every name follows the file unit rules (no path separator, no leading dot);
//! every record line is `key=value`; a rendition is valid UTF-8 with no control character other
//! than the line feed and the tab, and, for ASCII input, one character per octet less one per CR LF pair (never more). A small
//! size limit keeps each run bounded in memory and time.
//!
//! The same properties run on the stable toolchain in every test run
//! (`crates/swr-plugin-goes-hrit/tests/text.rs`, the `proptest` cases).
//!
//! Run, from the repository root's `fuzz/` folder: `cargo +nightly fuzz run text`

#![no_main]

use libfuzzer_sys::fuzz_target;
use swr_plugin_goes_hrit::lrit::{ProductKind, ReconstructedFile};
use swr_plugin_goes_hrit::text::{TextLimits, extract, render};
use swr_plugin_goes_hrit::unhandled::deliver;

const LIMITS: TextLimits = TextLimits { max_octets: 4096 };

fn file(kind: ProductKind, bytes: Vec<u8>) -> ReconstructedFile {
    ReconstructedFile {
        channel: 9,
        apid: 300,
        file_counter: 0,
        bytes,
        decompressed: None,
        compressed: false,
        kind,
        name: "NWS-FUZZ.lrit".to_owned(),
        complete: true,
        missing: Vec::new(),
        filled: Vec::new(),
        first_time: None,
        last_time: None,
    }
}

/// A text LRIT file around `data`: primary header and NOAA header (product 6).
fn text_file(data: &[u8]) -> Vec<u8> {
    let mut f = vec![0, 0, 16, 2, 0, 0, 0, 30];
    f.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    f.extend_from_slice(&[129, 0, 14]);
    f.extend_from_slice(b"NOAA");
    f.extend_from_slice(&[0, 6, 0, 0, 0, 0, 0]);
    f.extend_from_slice(data);
    f
}

fn check(bytes: Vec<u8>, data: Option<&[u8]>) {
    let x = extract(&file(ProductKind::Text, bytes), &LIMITS);
    assert!(x.products.len() <= 2);
    for p in &x.products {
        let name = &p.product.name;
        assert!(!name.contains(['/', '\\']) && !name.starts_with('.') && name.len() <= 255);
        assert!(p.product.record.encode().lines().all(|l| l.contains('=')));
        if p.kind.is_none() {
            let text = std::str::from_utf8(&p.product.bytes).expect("rendition is UTF-8");
            assert!(text.chars().all(|c| !c.is_control() || c == '\n' || c == '\t'));
        }
    }
    if let (Some(data), Some(original)) = (data, x.products.first()) {
        assert_eq!(original.product.bytes, data);
    }
}

fuzz_target!(|data: &[u8]| {
    check(text_file(data), Some(data));
    check(data.to_vec(), None);
    let raw = deliver(&file(ProductKind::Other, data.to_vec()));
    assert_eq!(raw.bytes, data);
    assert!(raw.record.encode().lines().all(|l| l.contains('=')));
    let pairs = data.windows(2).filter(|w| *w == b"\r\n").count();
    // One character per octet when no octet forms a multi-octet UTF-8 sequence; fewer otherwise
    // (the same rule as the property test of the plugin).
    let characters = render(data).text.chars().count();
    if data.iter().all(|&b| b < 0x80) {
        assert_eq!(characters, data.len() - pairs);
    } else {
        assert!(characters <= data.len() - pairs);
    }
});
