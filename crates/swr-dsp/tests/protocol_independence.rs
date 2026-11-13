// SPDX-License-Identifier: GPL-3.0-or-later

//! The demodulation blocks are generic (task 078): the sources of `src/demod/` outside its tests
//! name no protocol, satellite family or reference implementation; every value comes from the
//! caller (a protocol plugin holds the protocol's parameter set).

#![allow(clippy::unwrap_used)]

use std::path::Path;

/// Words that name a protocol, a satellite family or a reference implementation (any case).
const FORBIDDEN: &[&str] = &[
    "goes",
    "hrit",
    "lrit",
    "emwin",
    "noaa",
    "himawari",
    "meteor",
    "goesrecv",
    "goestools",
    "satdump",
];

#[test]
fn the_demodulation_blocks_name_no_protocol() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/demod");
    let mut offenders = Vec::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        // The tests and the synthetic signal generator describe test cases, not the blocks.
        if name == "tests.rs" || name == "testing.rs" {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        for (number, line) in text.lines().enumerate() {
            let lower = line.to_ascii_lowercase();
            for word in lower.split(|c: char| !c.is_ascii_alphanumeric()) {
                if FORBIDDEN.contains(&word) {
                    offenders.push(format!("{name}:{}: {word}", number + 1));
                }
            }
        }
    }
    assert!(offenders.is_empty(), "{offenders:#?}");
}
