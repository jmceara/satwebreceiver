// SPDX-License-Identifier: GPL-3.0-or-later

//! The built-in profile of JCSAT-2B (task 374): the satellite that transmits `HimawariCast`, not the
//! one that makes the images.

#![allow(clippy::unwrap_used)]

use swr_satellite::{Catalog, Orbit, Polarization, suggest};

#[test]
fn the_profile_is_the_transmitter_with_a_source_for_every_value() {
    let catalog = Catalog::builtin();
    assert!(catalog.skipped().is_empty(), "{:?}", catalog.skipped());
    let profile = catalog.get("jcsat-2b").unwrap();
    let Orbit::Geostationary { longitude_degrees } = &profile.orbit else {
        panic!("not geostationary");
    };
    assert!((longitude_degrees.value - 154.0).abs() < 1e-9);
    let [t] = &profile.transmissions[..] else {
        panic!("one transmission");
    };
    assert_eq!(t.plugin, "himawaricast");
    assert_eq!(t.frequency_hz.value, 4_148_000_000);
    assert_eq!(t.polarization, Polarization::Horizontal);
    let norad = profile.norad_id.as_ref().unwrap();
    for source in [
        &longitude_degrees.source,
        &profile.status.source,
        &t.frequency_hz.source,
        &norad.source,
    ] {
        assert!(source.contains("himawaricast.md"), "{source}");
    }
    // The down-converter is said where the satellite is chosen.
    let notes = profile.pointing_notes.as_deref().unwrap();
    assert!(notes.contains("1002 MHz") && notes.contains("frequency override"));
}

#[test]
fn it_is_not_the_suggestion_of_the_first_use() {
    assert_ne!(suggest(&Catalog::builtin()).unwrap().id, "jcsat-2b");
}
