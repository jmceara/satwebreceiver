// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target of the EMWIN handler and its ZIP reader (`swr_plugin_goes_hrit::emwin`, task 084):
//! EMWIN files and their archives come from the air and are untrusted. The input is used three
//! ways: as an archive (`read_zip`), as the data field of an EMWIN file flagged as a ZIP archive,
//! and as a whole LRIT file. Properties: no panic; never more than `max_entries + 1` products;
//! expanded members within `max_total_octets`; every product name follows the file unit rules (no
//! path separator, no parent reference); every record is one `key=value` per line. Small limits
//! keep each run bounded in memory and time.
//!
//! The same properties run on the stable toolchain in every test run
//! (`crates/swr-plugin-goes-hrit/tests/emwin.rs`, the `proptest` cases).
//!
//! Run, from the repository root's `fuzz/` folder: `cargo +nightly fuzz run emwin`

#![no_main]

use libfuzzer_sys::fuzz_target;
use swr_plugin_goes_hrit::emwin::{COMPRESSION_ZIP, EmwinLimits, extract, read_zip};
use swr_plugin_goes_hrit::lrit::{ProductKind, ReconstructedFile};
use swr_plugin_goes_hrit::product::ProductStatus;

const LIMITS: EmwinLimits = EmwinLimits {
    max_entries: 4,
    max_entry_octets: 64 << 10,
    max_total_octets: 128 << 10,
};

fn file(bytes: Vec<u8>) -> ReconstructedFile {
    ReconstructedFile {
        channel: 20,
        apid: 0,
        file_counter: 0,
        bytes,
        decompressed: None,
        compressed: false,
        kind: ProductKind::Emwin,
        name: "A_FXUS62KRAH112340_C_KWIN_20261111234015_382156-2-AFDRAHNC.lrit".to_owned(),
        complete: true,
        missing: Vec::new(),
        filled: Vec::new(),
        first_time: None,
        last_time: None,
    }
}

/// An EMWIN LRIT file around `data`: primary header, NOAA header (product 9, compression 10).
fn zipped(data: &[u8]) -> Vec<u8> {
    let mut f = vec![0, 0, 16, 2, 0, 0, 0, 30];
    f.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    f.extend_from_slice(&[129, 0, 14]);
    f.extend_from_slice(b"NOAA");
    f.extend_from_slice(&[0, 9, 0, 0, 0, 0, COMPRESSION_ZIP]);
    f.extend_from_slice(data);
    f
}

fn check(file: &ReconstructedFile) {
    let x = extract(file, &LIMITS);
    assert!(!x.products.is_empty() && x.products.len() <= LIMITS.max_entries + 1);
    let expanded: usize = x
        .products
        .iter()
        .filter(|p| p.product.status == ProductStatus::Complete)
        .map(|p| p.product.bytes.len())
        .sum();
    assert!(expanded <= LIMITS.max_total_octets.max(file.bytes.len()));
    for p in &x.products {
        let name = &p.product.name;
        assert!(!name.contains(['/', '\\']) && !name.starts_with('.') && name.len() <= 255);
        assert!(p.product.record.encode().lines().all(|l| l.contains('=')));
    }
}

fuzz_target!(|data: &[u8]| {
    if let Ok(entries) = read_zip(data, &LIMITS) {
        assert!(entries.len() <= LIMITS.max_entries);
    }
    check(&file(zipped(data)));
    check(&file(data.to_vec()));
});
