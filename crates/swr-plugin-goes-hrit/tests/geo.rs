// SPDX-License-Identifier: GPL-3.0-or-later

//! Task 213: geographic reference data. The data are the SYNTHETIC fixture of
//! `tests/data/geo` (square counties and zones around lat 30–32, lon -100 to -95, built by
//! `tools/geo-reference/build_reference.py`), not official NWS data.

#![allow(clippy::unwrap_used, clippy::unnecessary_wraps)]

use std::time::Instant;

use swr_plugin_goes_hrit::bulletin::Polygon;
use swr_plugin_goes_hrit::geo::{
    point_in_bulletin_polygon, point_in_ring, Codes, Coord, GeoError, LazyReference, PointPosition,
    ReferenceData, Resolution, FORMAT_VERSION,
};

const FIXTURE: &[u8] = include_bytes!("data/geo/synthetic-reference.bin");

fn data() -> ReferenceData {
    ReferenceData::parse(FIXTURE).unwrap()
}

fn c(lat: f64, lon: f64) -> Coord {
    Coord { lat, lon }
}

fn codes(county: Option<&str>, zone: Option<&str>) -> Codes {
    Codes {
        county: county.map(str::to_owned),
        zone: zone.map(str::to_owned),
    }
}

#[test]
fn metadata_and_lookup() {
    let d = data();
    assert_eq!(d.metadata.version, "synthetic-1");
    assert_eq!(d.zones().len(), 6);
    let z = d.zone("xxc001").unwrap();
    assert_eq!(z.name, "Alpha County");
    assert_eq!(z.state(), "XX");
    assert!(z.is_county());
    assert!((z.centroid.lat - 30.5).abs() < 1e-4 && (z.centroid.lon + 99.5).abs() < 1e-4);
    assert!(!d.zone("XXZ010").unwrap().is_county());
    assert!(d.zone("XXC999").is_none());
}

#[test]
fn places_resolve_to_county_and_zone() {
    let d = data();
    let cases = [
        ("Alphaville", Some("XX"), Some("XXC001"), Some("XXZ011")),
        ("betaton", Some("xx"), Some("XXC002"), Some("XXZ010")),
        ("Rimton", None, Some("XXC003"), None),
    ];
    for (name, state, county, zone) in cases {
        assert_eq!(
            d.resolve_place(name, state),
            Resolution::Exact(codes(county, zone)),
            "{name}"
        );
    }
}

#[test]
fn unsupported_is_never_guessed() {
    let d = data();
    // Not in the table, outside every boundary, inside a hole, ambiguous without a state.
    assert_eq!(d.resolve_place("Atlantis", None), Resolution::Unsupported);
    assert_eq!(
        d.resolve_place("Nowhere", Some("XX")),
        Resolution::Unsupported
    );
    assert_eq!(
        d.resolve_place("Ringtown", Some("XX")),
        Resolution::Unsupported
    );
    assert_eq!(d.resolve_place("Twin", None), Resolution::Unsupported);
    assert!(matches!(
        d.resolve_place("Twin", Some("YY")),
        Resolution::Exact(_)
    ));
    assert_eq!(d.resolve_point(c(0.0, 0.0)), Resolution::Unsupported);
}

#[test]
fn boundary_less_zone_is_approximate() {
    let d = data();
    assert_eq!(
        d.resolve_place("Pointville", Some("XX")),
        Resolution::Approximate(codes(Some("XXC090"), None))
    );
    // Far from the centroid (about 55 km): outside the radius.
    assert_eq!(d.resolve_point(c(40.5, -90.0)), Resolution::Unsupported);
}

#[test]
fn point_in_ring_inside_outside_edge() {
    let sq = [c(0.0, 0.0), c(0.0, 2.0), c(2.0, 2.0), c(2.0, 0.0)];
    assert_eq!(point_in_ring(c(1.0, 1.0), &sq), PointPosition::Inside);
    assert_eq!(point_in_ring(c(3.0, 1.0), &sq), PointPosition::Outside);
    assert_eq!(point_in_ring(c(1.0, -0.1), &sq), PointPosition::Outside);
    assert_eq!(point_in_ring(c(0.0, 1.0), &sq), PointPosition::Edge);
    assert_eq!(point_in_ring(c(1.0, 2.0), &sq), PointPosition::Edge);
    assert_eq!(point_in_ring(c(2.0, 2.0), &sq), PointPosition::Edge);
    // Concave "C": the notch is outside.
    let cshape = [
        c(0.0, 0.0),
        c(0.0, 3.0),
        c(1.0, 3.0),
        c(1.0, 1.0),
        c(2.0, 1.0),
        c(2.0, 3.0),
        c(3.0, 3.0),
        c(3.0, 0.0),
    ];
    assert_eq!(point_in_ring(c(1.5, 2.0), &cshape), PointPosition::Outside);
    assert_eq!(point_in_ring(c(0.5, 2.0), &cshape), PointPosition::Inside);
    assert_eq!(point_in_ring(c(1.5, 0.5), &cshape), PointPosition::Inside);
    assert_eq!(
        point_in_ring(c(1.0, 1.0), &[c(0.0, 0.0), c(1.0, 1.0)]),
        PointPosition::Outside
    );
}

#[test]
fn bulletin_polygon_uses_west_positive_hundredths() {
    // 29.00N–31.00N, 98.00W–96.00W, closed by the repeated first vertex as bulletins write it.
    let poly = Polygon {
        points: vec![
            (2900, 9800),
            (3100, 9800),
            (3100, 9600),
            (2900, 9600),
            (2900, 9800),
        ],
    };
    assert_eq!(
        point_in_bulletin_polygon(c(30.0, -97.0), &poly),
        PointPosition::Inside
    );
    assert_eq!(
        point_in_bulletin_polygon(c(30.0, 97.0), &poly),
        PointPosition::Outside
    );
    assert_eq!(
        point_in_bulletin_polygon(c(30.0, -95.0), &poly),
        PointPosition::Outside
    );
    assert_eq!(
        point_in_bulletin_polygon(c(31.0, -97.0), &poly),
        PointPosition::Edge
    );
}

#[test]
fn malformed_files_are_refused() {
    assert_eq!(
        ReferenceData::parse(b"nope").unwrap_err(),
        GeoError::BadMagic
    );
    let mut bad = FIXTURE.to_vec();
    bad[4] = FORMAT_VERSION + 1;
    assert_eq!(
        ReferenceData::parse(&bad).unwrap_err(),
        GeoError::UnsupportedVersion(FORMAT_VERSION + 1)
    );
    for n in 0..FIXTURE.len() {
        assert!(ReferenceData::parse(&FIXTURE[..n]).is_err(), "prefix {n}");
    }
}

fn load_fixture() -> Result<Vec<u8>, GeoError> {
    Ok(FIXTURE.to_vec())
}

#[test]
fn lazy_loading_happens_once_on_first_use() {
    let lazy = LazyReference::new(load_fixture);
    assert!(!lazy.is_loaded());
    assert_eq!(lazy.get().unwrap().zones().len(), 6);
    assert!(lazy.is_loaded());
    assert!(lazy.get().is_ok());
    let failing = LazyReference::new(|| Err(GeoError::Truncated));
    assert_eq!(failing.get().unwrap_err(), GeoError::Truncated);
    assert_eq!(failing.get().unwrap_err(), GeoError::Truncated);
}

/// Load time of the fixture, recorded for the development machine; the real figure is measured on
/// the real file (docs/protocols/weather-bulletins.md).
#[test]
fn fixture_load_time_is_small() {
    let t = Instant::now();
    let d = data();
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    assert!(ms < 500.0, "{ms} ms for {} zones", d.zones().len());
}
