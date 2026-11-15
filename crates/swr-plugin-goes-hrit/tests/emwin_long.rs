// SPDX-License-Identifier: GPL-3.0-or-later

//! EMWIN products of the 40-minute capture against goesproc (task 086, regression suite).
//!
//! The 912 EMWIN LRIT files of `goes19-hrit-emwin-long` (external `emwin-lrit.tar`) go through
//! the EMWIN handler's `extract`; the products must be the 912 goesproc wrote from the same files
//! (Goestools `80ece1a`, `emwin` handler), by name and by SHA-256, as listed in the set's
//! `expected/emwin-products.sha256`. External data only:
//!
//! ```text
//! cargo test -p swr-plugin-goes-hrit --release --test emwin_long -- --ignored --nocapture
//! ```

#![allow(clippy::unwrap_used, clippy::panic, clippy::print_stdout)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use sha2::{Digest, Sha256};
use swr_plugin_goes_hrit::emwin::{EmwinLimits, extract};
use swr_plugin_goes_hrit::lrit::{ProductKind, ReconstructedFile};
use swr_plugin_goes_hrit::product::ProductStatus;

const SET: &str = "tests/data/goes-hrit/goes19-hrit-emwin-long";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The members of a ustar archive (regular files, 512-octet blocks).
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

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut s, b| {
            use std::fmt::Write as _;
            let _ = write!(s, "{b:02x}");
            s
        })
}

#[test]
#[ignore = "external-data: goes19-hrit-emwin-long"]
fn ext_the_long_capture_emwin_files_give_goesproc_products() {
    let tar_path = root().join(SET).join("external/emwin-lrit.tar");
    assert!(
        tar_path.is_file(),
        "Not executed: {} is absent; regenerate it with tools/build-image-sets.py",
        tar_path.display()
    );
    let tar = std::fs::read(&tar_path).unwrap();
    let expected: BTreeMap<String, String> =
        std::fs::read_to_string(root().join(SET).join("expected/emwin-products.sha256"))
            .unwrap()
            .lines()
            .map(|l| {
                let (sha, name) = l.split_once("  ").unwrap();
                (name.to_owned(), sha.to_owned())
            })
            .collect();
    assert_eq!(expected.len(), 912);

    let limits = EmwinLimits::default();
    let mut got = BTreeMap::new();
    let mut archives = 0;
    let members = tar_members(&tar);
    assert_eq!(members.len(), 912);
    for (name, bytes) in members {
        let name = name.rsplit('/').next().unwrap().to_owned();
        let x = extract(&reconstructed(&name, bytes.to_vec()), &limits);
        assert!(x.name_parsed, "{name}");
        assert!(
            !x.damaged && x.rejected == 0 && x.nested == 0 && x.unsafe_names == 0,
            "{name}"
        );
        archives += usize::from(x.archive_read);
        let [p] = x.products.as_slice() else {
            panic!("{name}: {} products", x.products.len());
        };
        assert_eq!(p.product.status, ProductStatus::Complete, "{name}");
        let previous = got.insert(p.product.name.clone(), sha256_hex(&p.product.bytes));
        assert!(previous.is_none(), "{} twice", p.product.name);
    }
    let differing: Vec<&String> = expected
        .keys()
        .filter(|n| got.get(*n) != expected.get(*n))
        .collect();
    let extra: Vec<&String> = got.keys().filter(|n| !expected.contains_key(*n)).collect();
    println!(
        "{} products, {archives} from ZIP archives; differing or missing {}, extra {}",
        got.len(),
        differing.len(),
        extra.len()
    );
    assert!(differing.is_empty(), "differing or missing: {differing:?}");
    assert!(extra.is_empty(), "not written by goesproc: {extra:?}");
}
