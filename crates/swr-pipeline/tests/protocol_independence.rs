// SPDX-License-Identifier: GPL-3.0-or-later

//! `swr-pipeline` holds no protocol name, constant or satellite fact
//! (docs/architecture/pipelines.md#rules, rule 1): its sources never name a protocol or a
//! satellite family. Protocol knowledge comes from plugins through `swr-plugin`.

#![allow(clippy::unwrap_used)]

use std::path::Path;

/// Words that name a protocol, a transmission family or a satellite (whole words, any case).
const FORBIDDEN: &[&str] = &[
    "goes",
    "hrit",
    "lrit",
    "emwin",
    "grb",
    "gvar",
    "himawari",
    "himawaricast",
    "gk2a",
    "gk-2a",
    "noaa",
    "apt",
    "hrpt",
    "lrpt",
    "meteor",
    "metop",
    "ccsds",
    "vcdu",
    "goesrecv",
    "goestools",
];

fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .flat_map(|w| {
            // "gk-2a" is one word; other hyphenated words are checked part by part too.
            std::iter::once(w.to_ascii_lowercase()).chain(w.split('-').map(str::to_ascii_lowercase))
        })
}

fn scan(dir: &Path, offenders: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            scan(&path, offenders);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let text = std::fs::read_to_string(&path).unwrap();
            for (number, line) in text.lines().enumerate() {
                if let Some(word) = words(line).find(|w| FORBIDDEN.contains(&w.as_str())) {
                    offenders.push(format!("{}:{}: {word}", path.display(), number + 1));
                }
            }
        }
    }
}

#[test]
fn the_engine_names_no_protocol_or_satellite() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut offenders = Vec::new();
    scan(&src, &mut offenders);
    assert!(offenders.is_empty(), "{offenders:#?}");
}

#[test]
fn the_check_finds_a_protocol_name() {
    assert!(words("let rate = Goes::HRIT_RATE;").any(|w| w == "goes"));
    assert!(words("// GK-2A link").any(|w| w == "gk-2a"));
    assert!(!words("adapt the capacity").any(|w| FORBIDDEN.contains(&w.as_str())));
}
