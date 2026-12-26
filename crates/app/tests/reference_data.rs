// SPDX-License-Identifier: GPL-3.0-or-later

//! The reference data sets: GOES HRIT (task 077, `tests/data/goes-hrit/README.md`), Meteor LRPT
//! (task 288, `tests/data/meteor-lrpt/README.md`) and `HimawariCast` (task 368,
//! `tests/data/himawaricast/README.md`).
//!
//! Always run (no hardware, no external file): every `manifest.json` follows the format of
//! `docs/development/reference-data.md`, every file kept in the repository matches the size and
//! SHA-256 of its manifest, and the catalogue lists every set (and only existing ones).
//!
//! External data (`ext_` tests, ignored by default): each IQ recording is checked against its
//! manifest and replayed through the IQ file source, which must deliver exactly the recorded
//! number of samples (a WAV recording is checked against its header instead). The recordings are
//! looked up in `tests/data/<protocol>/<set>/external/` or,
//! when `SWR_REFERENCE_DATA` is set, in `$SWR_REFERENCE_DATA/<set>/external/`:
//!
//! ```text
//! cargo test -p satwebreceiver --release --test reference_data -- --ignored ext_ --nocapture
//! ```
//!
//! An absent external file makes the test fail with "Not executed: <reason>": it never passes
//! silently.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::too_many_lines
)]

mod common;

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use common::reference_sets::{self, manifest, protocol_roots, sha256_of};
use serde_json::Value;

const CATEGORIES: [&str; 4] = ["nominal", "degraded", "incomplete", "error-case"];
const ORIGINS: [&str; 4] = ["recorded", "synthetic", "third-party", "derived"];
const STORED: [&str; 2] = ["input/", "expected/"];

/// The set directories of one protocol folder: every folder that holds a manifest.
fn sets_in(root: &Path) -> Vec<(String, PathBuf)> {
    let mut sets: Vec<_> = std::fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.join("manifest.json").is_file())
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), p))
        .collect();
    sets.sort();
    sets
}

/// The set directories of every protocol folder.
fn sets() -> Vec<(String, PathBuf)> {
    protocol_roots().iter().flat_map(|r| sets_in(r)).collect()
}

fn is_sha256(value: &Value) -> bool {
    value.as_str().is_some_and(|s| {
        s.len() == 64
            && s.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    })
}

/// A relative path that stays inside the set.
fn is_contained(path: &str) -> bool {
    !path.is_empty()
        && Path::new(path)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
}

/// Checks one manifest; returns its problems.
fn check_set(id: &str, dir: &Path, ids: &BTreeSet<String>) -> Vec<String> {
    let m = manifest(dir);
    let mut problems = Vec::new();
    let mut fail = |what: String| problems.push(format!("{id}: {what}"));
    if m.get("format_version").and_then(Value::as_u64) != Some(1) {
        fail("format_version is not 1".into());
    }
    if text(&m, "id") != Some(id) {
        fail("id differs from the directory name".into());
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        fail("id is not lowercase and hyphen-separated".into());
    }
    if text(&m, "description").is_none() {
        fail("no description".into());
    }
    if !text(&m, "category").is_some_and(|c| CATEGORIES.contains(&c)) {
        fail("category is not one of the four".into());
    }
    let origin = m.get("origin").cloned().unwrap_or(Value::Null);
    match text(&origin, "kind") {
        Some(kind) if ORIGINS.contains(&kind) => {
            let needed: &[&str] = match kind {
                "recorded" => &["station", "equipment", "date"],
                "synthetic" => &["generator", "seed"],
                "third-party" => &["source", "license"],
                _ => &["from", "procedure"],
            };
            for key in needed {
                if origin.get(*key).is_none() {
                    fail(format!("origin of kind {kind} has no {key}"));
                }
            }
            if kind == "derived" && !text(&origin, "from").is_some_and(|f| ids.contains(f)) {
                fail("origin.from names no set of the catalogue".into());
            }
        }
        _ => fail("origin.kind is missing or unknown".into()),
    }
    let redistribution = text(&m, "redistribution");
    if redistribution.is_none() {
        fail("no redistribution".into());
    }
    if !m.get("tasks").and_then(Value::as_array).is_some_and(|t| {
        !t.is_empty() && t.iter().all(|v| v.as_str().is_some_and(|s| s.len() == 3))
    }) {
        fail("tasks is not a list of task numbers".into());
    }

    let inputs = m
        .get("inputs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if inputs.is_empty() {
        fail("no input".into());
    }
    for input in &inputs {
        let path = text(input, "path").unwrap_or_default();
        if !is_contained(path) || !(path.starts_with("input/") || path.starts_with("external/")) {
            fail(format!(
                "input path {path:?} is not under input/ or external/"
            ));
            continue;
        }
        if !is_sha256(&input["sha256"]) || input.get("size").and_then(Value::as_u64).is_none() {
            fail(format!("{path}: size or sha256 missing"));
        }
        if path.starts_with("external/") {
            if text(input, "location").is_none() {
                fail(format!("{path}: external without location"));
            }
        } else if redistribution == Some("not-redistributable") {
            fail(format!(
                "{path}: a non-redistributable input must be external"
            ));
        }
    }

    let expected = m
        .get("expected")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if expected.is_empty() {
        fail("no expected result".into());
    }
    for e in &expected {
        match text(e, "kind") {
            Some("exact") => {
                let path = text(e, "path").unwrap_or_default();
                let stored = STORED.iter().any(|p| path.starts_with(p));
                if !is_contained(path) || !(stored || path.starts_with("output/")) {
                    fail(format!(
                        "exact result path {path:?} is not under expected/ or output/"
                    ));
                }
                if !is_sha256(&e["sha256"]) {
                    fail(format!("{path}: exact result without sha256"));
                }
                if stored && e.get("size").and_then(Value::as_u64).is_none() {
                    fail(format!("{path}: stored result without size"));
                }
            }
            Some("bounds") => {
                if text(e, "metric").is_none() || (e.get("min").is_none() && e.get("max").is_none())
                {
                    fail("bounds without metric or limits".into());
                }
            }
            Some("reference") => {
                let by_set = text(e, "set").is_some_and(|s| ids.contains(s));
                let by_path = text(e, "path")
                    .is_some_and(|p| is_contained(p) && p.starts_with("expected/"))
                    && is_sha256(&e["sha256"]);
                if !by_set && !by_path {
                    fail("reference result names neither a set of the catalogue nor a file".into());
                }
            }
            _ => fail("expected result of unknown kind".into()),
        }
    }
    if !expected.iter().all(|e| e.get("kind").is_some()) {
        fail("expected result without kind".into());
    }
    if m.get("reference").is_some_and(|r| {
        ["tool", "commit", "configuration", "platform", "date"]
            .iter()
            .any(|k| text(r, k).is_none())
    }) {
        fail("reference lacks tool, commit, configuration, platform or date".into());
    }

    // Every stored file of the manifest matches; nothing stored is left out of it.
    let mut listed = BTreeSet::new();
    for entry in inputs.iter().chain(expected.iter()) {
        let Some(path) = text(entry, "path") else {
            continue;
        };
        if !STORED.iter().any(|p| path.starts_with(p)) {
            continue;
        }
        listed.insert(path.to_owned());
        let file = dir.join(path);
        if !file.is_file() {
            fail(format!("{path} is listed but absent"));
            continue;
        }
        let (size, sha) = sha256_of(&file);
        if Some(size) != entry.get("size").and_then(Value::as_u64) {
            fail(format!("{path}: size {size} differs from the manifest"));
        }
        if Some(sha.as_str()) != entry.get("sha256").and_then(Value::as_str) {
            fail(format!("{path}: sha256 {sha} differs from the manifest"));
        }
    }
    for stored in STORED {
        for file in files_under(&dir.join(stored)) {
            let rel = file
                .strip_prefix(dir)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if !listed.contains(&rel) {
                fail(format!("{rel} is stored but not in the manifest"));
            }
        }
    }
    problems
}

fn files_under(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(files_under(&path));
        } else {
            out.push(path);
        }
    }
    out
}

#[test]
fn every_manifest_follows_the_format_and_matches_its_stored_files() {
    for root in protocol_roots() {
        assert!(
            !sets_in(&root).is_empty(),
            "no reference data set found under {}",
            root.display()
        );
    }
    let sets = sets();
    let ids: BTreeSet<String> = sets.iter().map(|(id, _)| id.clone()).collect();
    assert_eq!(ids.len(), sets.len(), "a set id is used by two protocols");
    let problems: Vec<String> = sets
        .iter()
        .flat_map(|(id, dir)| check_set(id, dir, &ids))
        .collect();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn the_validator_reports_a_broken_set() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("reference-broken-set");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("input")).unwrap();
    std::fs::create_dir_all(dir.join("expected")).unwrap();
    std::fs::write(dir.join("input/a.bin"), b"abc").unwrap();
    std::fs::write(dir.join("expected/stray.bin"), b"x").unwrap();
    let manifest = serde_json::json!({
        "format_version": 1,
        "id": "other-name",
        "description": "broken",
        "category": "fine",
        "origin": { "kind": "derived", "from": "no-such-set", "procedure": "p" },
        "redistribution": "not-redistributable",
        "tasks": ["077"],
        "inputs": [
            { "path": "input/a.bin", "size": 3, "sha256": "0".repeat(64) },
            { "path": "external/../../escape", "size": 1, "sha256": "0".repeat(64) }
        ],
        "expected": [ { "kind": "bounds", "metric": "m" }, { "kind": "guess" } ]
    });
    std::fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
    let problems = check_set("broken-set", &dir, &BTreeSet::new()).join("\n");
    for wanted in [
        "id differs",
        "category",
        "origin.from",
        "must be external",
        "not under input/ or external/",
        "bounds without metric or limits",
        "unknown kind",
        "input/a.bin: sha256",
        "expected/stray.bin is stored but not in the manifest",
    ] {
        assert!(
            problems.contains(wanted),
            "{wanted:?} not reported in:\n{problems}"
        );
    }
}

#[test]
fn the_catalogue_lists_every_set_and_only_existing_ones() {
    for root in protocol_roots() {
        check_catalogue(&root);
    }
}

fn check_catalogue(root: &Path) {
    let catalogue = std::fs::read_to_string(root.join("README.md")).unwrap();
    let ids: BTreeSet<String> = sets_in(root).into_iter().map(|(id, _)| id).collect();
    for id in &ids {
        assert!(
            catalogue.contains(&format!("[{id}]({id}/manifest.json)")),
            "the catalogue does not list {id}"
        );
    }
    // Every link of the catalogue to a manifest names a set that exists.
    for (at, _) in catalogue.match_indices("/manifest.json)") {
        let start = catalogue[..at].rfind('(').unwrap() + 1;
        let id = &catalogue[start..at];
        assert!(
            ids.contains(id),
            "the catalogue links {id}, which has no manifest"
        );
    }
}

#[test]
fn derivation_tools_named_by_the_manifests_exist() {
    for (id, dir) in sets() {
        let m = manifest(&dir);
        for tool in m["origin"]
            .get("tools")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let tool = tool.as_str().unwrap();
            let protocol = dir.parent().unwrap();
            // The capture scripts of the station are not part of the public copy of the repository,
            // which is told apart by the development rules it does not carry either.
            let public = !Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../AGENTS.md")
                .is_file();
            if public && tool.ends_with("capture-goes19.sh") {
                continue;
            }
            assert!(protocol.join(tool).is_file(), "{id}: {tool} is absent");
        }
    }
}

// --- External data ------------------------------------------------------------------------------

/// Checks the external recording of `id` against its manifest and replays it through the IQ file
/// source; the samples delivered must equal the `iq_samples` metric.
fn replay(id: &str) {
    let mut samples = 0u64;
    let mut discontinuities = 0u32;
    let m = reference_sets::stream_recording(id, &mut |block, discontinuity| {
        samples += block.len() as u64;
        discontinuities += u32::from(discontinuity && samples > block.len() as u64);
    });
    let (min, max) = reference_sets::metric(&m, "iq_samples");
    println!("{id}: {samples} samples replayed, {discontinuities} discontinuities");
    assert_eq!(Some(samples), min, "{id}: samples replayed");
    assert_eq!(Some(samples), max, "{id}: samples replayed");
    assert_eq!(discontinuities, 0, "{id}: the recording has no loss marker");
}

#[test]
#[ignore = "external-data: goes19-hrit-iq-nominal"]
fn ext_goes19_hrit_iq_nominal_replays_every_sample() {
    replay("goes19-hrit-iq-nominal");
}

#[test]
#[ignore = "external-data: goes19-hrit-iq-degraded"]
fn ext_goes19_hrit_iq_degraded_replays_every_sample() {
    replay("goes19-hrit-iq-degraded");
}

#[test]
#[ignore = "external-data: goes19-hrit-iq-noise"]
fn ext_goes19_hrit_iq_noise_replays_every_sample() {
    replay("goes19-hrit-iq-noise");
}

#[test]
#[ignore = "external-data: goes19-hrit-iq-nominal-awgn25"]
fn ext_goes19_hrit_iq_nominal_awgn25_replays_every_sample() {
    replay("goes19-hrit-iq-nominal-awgn25");
}

/// Checks the external WAV recording of `id` against its manifest and its header: 16-bit stereo
/// PCM (I, Q) at the manifest's rate, holding exactly the `iq_samples` metric.
fn check_wav(id: &str) {
    let path = reference_sets::external_input(id, ".wav");
    let m = manifest(&reference_sets::set_dir(id));
    let bytes = std::fs::read(&path).unwrap();
    let u16_at = |i: usize| u16::from_le_bytes([bytes[i], bytes[i + 1]]);
    let u32_at =
        |i: usize| u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
    assert_eq!(
        (&bytes[0..4], &bytes[8..12]),
        (&b"RIFF"[..], &b"WAVE"[..]),
        "{id}: RIFF/WAVE"
    );
    let mut at = 12;
    let mut format = None;
    let mut samples = None;
    while at + 8 <= bytes.len() {
        let size = u32_at(at + 4) as usize;
        match &bytes[at..at + 4] {
            b"fmt " => {
                format = Some((
                    u16_at(at + 8),
                    u16_at(at + 10),
                    u32_at(at + 12),
                    u16_at(at + 22),
                ));
            }
            b"data" => {
                assert_eq!(
                    at + 8 + size,
                    bytes.len(),
                    "{id}: the data chunk ends the file"
                );
                samples = Some(size as u64 / 4);
                break;
            }
            _ => {}
        }
        at += 8 + size + (size & 1);
    }
    let rate = m["signal"]["sample_rate"]
        .as_u64()
        .map(|r| u32::try_from(r).unwrap());
    assert_eq!(
        format,
        Some((1, 2, rate.unwrap(), 16)),
        "{id}: PCM, 2 channels, rate, 16 bits"
    );
    let (min, max) = reference_sets::metric(&m, "iq_samples");
    println!(
        "{id}: {} complex samples at {} S/s",
        samples.unwrap(),
        rate.unwrap()
    );
    assert_eq!(samples, min, "{id}: samples");
    assert_eq!(samples, max, "{id}: samples");
}

#[test]
#[ignore = "external-data: meteor-m2-lrpt-iq-72k-third-party"]
fn ext_meteor_m2_lrpt_iq_72k_third_party_matches_its_manifest() {
    check_wav("meteor-m2-lrpt-iq-72k-third-party");
}
