// SPDX-License-Identifier: GPL-3.0-or-later

//! The built-in Meteor-M profiles (task 291): each loads against the contract (schema version 3)
//! with a source and a date on every verified field, is in a non-geostationary orbit found by its
//! NORAD number, and names the Meteor LRPT plugin and its transmission mode without copying a
//! protocol value.

#![allow(clippy::unwrap_used)]

use swr_satellite::{Catalog, OperationalStatus, Orbit, Polarization, suggest};

const EXPECTED: [(&str, u32); 2] = [("meteor-m2-3", 57166), ("meteor-m2-4", 59051)];

#[test]
fn the_meteor_profiles_load_in_a_non_geostationary_orbit() {
    let catalog = Catalog::builtin();
    assert!(catalog.skipped().is_empty(), "{:?}", catalog.skipped());
    for (id, norad) in EXPECTED {
        let profile = catalog.get(id).unwrap();
        assert!(!profile.synthetic);
        assert_eq!(profile.profile_version, 1);
        assert_eq!(profile.status.value, OperationalStatus::Transmitting);
        let Orbit::Other {
            orbital_data_reference,
        } = &profile.orbit
        else {
            panic!("{id}: not geostationary");
        };
        assert_eq!(orbital_data_reference.value, norad.to_string());
        assert_eq!(profile.norad_id.as_ref().unwrap().value, norad);
        assert!(
            profile
                .pointing_notes
                .as_deref()
                .unwrap()
                .contains("137 MHz")
        );
    }
}

#[test]
fn every_verified_field_has_a_source_and_a_date() {
    let catalog = Catalog::builtin();
    for (id, _) in EXPECTED {
        let profile = catalog.get(id).unwrap();
        let Orbit::Other {
            orbital_data_reference,
        } = &profile.orbit
        else {
            panic!("{id}");
        };
        let norad = profile.norad_id.as_ref().unwrap();
        let t = &profile.transmissions[0];
        for (source, date) in [
            (&profile.status.source, &profile.status.verified_on),
            (
                &orbital_data_reference.source,
                &orbital_data_reference.verified_on,
            ),
            (&norad.source, &norad.verified_on),
            (&t.frequency_hz.source, &t.frequency_hz.verified_on),
        ] {
            assert!(source.contains("meteor-lrpt.md"), "{id}: {source}");
            assert_eq!(date, "2026-11-22", "{id}");
        }
    }
}

#[test]
fn each_names_the_lrpt_plugin_and_its_mode_without_protocol_values() {
    let catalog = Catalog::builtin();
    for (id, _) in EXPECTED {
        let profile = catalog.get(id).unwrap();
        assert_eq!(profile.transmissions.len(), 1, "{id}");
        let t = &profile.transmissions[0];
        assert_eq!(t.id, "lrpt");
        assert_eq!(t.plugin, "meteor-lrpt");
        assert_eq!(t.frequency_hz.value, 137_900_000);
        assert_eq!(t.polarization, Polarization::RightHandCircular);
        assert_eq!(t.mode_reference.as_deref(), Some("oqpsk-72k"));
        assert!(t.symbol_rate_reference.is_none());
    }
}

#[test]
fn the_first_use_suggestion_stays_a_geostationary_profile() {
    // The suggestion is the first transmitting profile in identifier order: adding the Meteor
    // profiles (sorted after the GOES ones) does not change it.
    assert_eq!(suggest(&Catalog::builtin()).unwrap().id, "goes-18");
}
