// SPDX-License-Identifier: GPL-3.0-or-later

//! The built-in GOES-R series profiles (task 167): each loads against the contract with a source
//! and a verification date on every verified field, points to the one GOES-R HRIT plugin, and a
//! satellite that is not transmitting is never suggested. A scan checks that no other crate names
//! a satellite.

#![allow(clippy::unwrap_used)]

use std::path::Path;

use swr_satellite::{Catalog, OperationalStatus, Orbit, Profile, suggest};

const IDS: [&str; 3] = ["goes-16", "goes-18", "goes-19"];

/// The GOES-R profiles of the built-in catalog (the other built-in profiles have their own tests).
fn goes() -> Vec<Profile> {
    Catalog::builtin()
        .profiles()
        .iter()
        .filter(|p| p.id.starts_with("goes-"))
        .cloned()
        .collect()
}

#[test]
fn the_three_profiles_load_without_being_skipped() {
    let catalog = Catalog::builtin();
    assert!(catalog.skipped().is_empty(), "{:?}", catalog.skipped());
    let ids: Vec<String> = goes().into_iter().map(|p| p.id).collect();
    assert_eq!(ids, IDS);
    assert!(catalog.profiles().iter().all(|p| !p.synthetic));
}

#[test]
fn every_verified_field_has_a_source_and_a_date() {
    for profile in &goes() {
        let mut checked = vec![(&profile.status.source, &profile.status.verified_on)];
        match &profile.orbit {
            Orbit::Geostationary { longitude_degrees } => {
                checked.push((&longitude_degrees.source, &longitude_degrees.verified_on));
            }
            Orbit::Other { .. } => panic!("{}: GOES-R satellites are geostationary", profile.id),
        }
        for t in &profile.transmissions {
            checked.push((&t.frequency_hz.source, &t.frequency_hz.verified_on));
        }
        for (source, date) in checked {
            assert!(source.contains("ospo.noaa.gov"), "{}: {source}", profile.id);
            assert!(date.starts_with("2026-"), "{}: {date}", profile.id);
        }
        assert_eq!(profile.profile_version, 1);
    }
}

#[test]
fn all_profiles_point_to_the_same_protocol_plugin_and_carry_no_protocol_parameters() {
    for profile in &goes() {
        assert_eq!(profile.transmissions.len(), 1, "{}", profile.id);
        let t = &profile.transmissions[0];
        assert_eq!(t.plugin, "goes-hrit");
        assert_eq!(t.frequency_hz.value, 1_694_100_000);
        assert!(t.symbol_rate_reference.is_none());
        assert!(t.mode_reference.is_none());
    }
}

#[test]
fn only_a_transmitting_satellite_is_suggested_and_the_spare_is_never_the_default() {
    let catalog = Catalog::builtin();
    let status = |id: &str| catalog.get(id).unwrap().status.value;
    assert_eq!(status("goes-16"), OperationalStatus::Standby);
    assert_eq!(status("goes-18"), OperationalStatus::Transmitting);
    assert_eq!(status("goes-19"), OperationalStatus::Transmitting);
    // First transmitting profile in identifier order, not a choice by station location.
    assert_eq!(suggest(&catalog).unwrap().id, "goes-18");
}

#[test]
fn every_profile_carries_its_verified_norad_number_read_as_the_current_schema() {
    let expected = [("goes-16", 41866), ("goes-18", 51850), ("goes-19", 60133)];
    for profile in &goes() {
        // The files are version 2, migrated to the current version when read.
        assert_eq!(
            profile.schema_version,
            swr_satellite::PROFILE_SCHEMA_VERSION,
            "{}",
            profile.id
        );
        let norad = profile.norad_id.as_ref().expect(&profile.id);
        let want = expected.iter().find(|(id, _)| *id == profile.id).unwrap().1;
        assert_eq!(norad.value, want, "{}", profile.id);
        assert!(!norad.source.trim().is_empty() && norad.verified_on.starts_with("2026-"));
    }
}

#[test]
fn no_other_crate_names_a_satellite() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    // A test string in `swr-config` checks that `goes-19` is a valid identifier; it is not
    // satellite-specific logic. The default enhancement rules (task 380) are data: the satellites a
    // colour table was made for are the value of the selector of its rule.
    // Task 385 reviewed the `enhancement.rs` exception and kept it: `swr-satellite` depends on
    // `swr-config`, so the default rules (built in `swr-config`) cannot read a table of
    // `swr-satellite`. Removing it needs either the default rules built in a crate above both
    // (a change of where `default_rules` lives and of every caller) or the profile identifiers
    // moved into `swr-config` as data, which is the opposite of this test's purpose; both are
    // larger than a few functions. The test still fails for a name in any other file.
    let allowed = [
        "swr-config/src/schema/enhancement.rs",
        "swr-config/src/schema/satellites.rs",
        // The built-in example recipes are data too: the title and the selector of the ones made for the
        // tables of a relayed satellite (task 380).
        "swr-image-proc/src/compose/examples.rs",
    ];
    let mut offenders = Vec::new();
    for entry in std::fs::read_dir(&crates).unwrap() {
        let dir = entry.unwrap().path();
        if dir.file_name().is_some_and(|n| n == "swr-satellite") {
            continue;
        }
        scan(&dir.join("src"), &crates, &allowed, &mut offenders);
    }
    assert!(
        offenders.is_empty(),
        "satellite names in code: {offenders:?}"
    );
}

fn scan(dir: &Path, root: &Path, allowed: &[&str], offenders: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            scan(&path, root, allowed, offenders);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let relative = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/");
            let relative = relative.trim_start_matches("../").to_owned();
            if allowed.iter().any(|a| relative.ends_with(a)) {
                continue;
            }
            // Only production code counts: a unit-test module (and a file that is only tests) may use a
            // satellite name as sample data, and a comment may name one to explain a rule.
            let only_tests = path
                .file_name()
                .is_some_and(|n| n == "tests.rs" || n.to_string_lossy().ends_with("_tests.rs"));
            if only_tests || relative.contains("/tests/") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let production = text.split("#[cfg(test)]").next().unwrap_or_default();
            let text = production
                .lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join(
                    "
",
                )
                .to_lowercase();
            if [
                "goes-16",
                "goes-18",
                "goes-19",
                "goes16",
                "goes18",
                "goes19",
                "meteor-m2-3",
                "meteor-m2-4",
                "meteor-m n2",
            ]
            .iter()
            .any(|name| text.contains(name))
            {
                offenders.push(relative);
            }
        }
    }
}
