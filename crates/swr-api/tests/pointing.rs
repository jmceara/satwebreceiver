// SPDX-License-Identifier: GPL-3.0-or-later

//! The pointing resource (tasks 111 and 112): the angles from the registered station to a tracked
//! satellite. The station must be registered; the satellite is the one named or the target; the
//! position is nominal or orbital and is labelled with its source, the elements with their age;
//! the azimuth is true, magnetic only with the operator's declination (named with its source) and
//! absent under the satellite; a satellite with no position says so.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
// Scenario tests read top to bottom; fixtures build text and numbers directly.
#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use std::sync::Arc;
use std::time::UNIX_EPOCH;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use serde_json::{Value, json};
use swr_api::{
    ALIGNMENT_PHONE_PATH, AccessPolicy, ApiContext, Asset, AssetSource, ConfigServices, ORBITAL_UPLOAD_PATH,
    POINTING_PATH, SATELLITE_OFFER_PATH, SystemStatus, router,
};
use swr_config::{ConfigManager, Pointing, PointingSatellite, Real, Settings, Station};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState, ThreadManager,
};
use swr_satellite::{Catalog, SatelliteManager};
use swr_storage::db::{Database, DatabaseOptions};
use tower::ServiceExt;

struct NoAssets;

impl AssetSource for NoAssets {
    fn get(&self, _name: &str) -> Option<Asset> {
        None
    }
}

const GEO_1: &str = "1 41866U 16071A   26322.50000000  .00000100  00000-0  00000+0 0  9998";
const GEO_2: &str = "2 41866   0.0200 270.0000 0001000  90.0000 270.0000  1.00271000 10000";

fn checksum(body: &str) -> u32 {
    body.chars()
        .map(|c| match c {
            '0'..='9' => c.to_digit(10).unwrap(),
            '-' => 1,
            _ => 0,
        })
        .sum::<u32>()
        % 10
}

/// A geostationary element set for `norad`, with the epoch `age_days` before now.
fn tle(norad: u64, age_days: f64) -> String {
    let moment = time::OffsetDateTime::now_utc() - time::Duration::seconds_f64(age_days * 86_400.0);
    let seconds = f64::from(moment.hour()) * 3_600.0
        + f64::from(moment.minute()) * 60.0
        + f64::from(moment.second());
    let fraction = (seconds / 86_400.0 * 1e8).floor();
    let epoch = format!(
        "{:02}{:03}.{:08}",
        moment.year() % 100,
        moment.ordinal(),
        fraction as u64
    );
    let id = format!("{norad:05}");
    let line1 = format!(
        "{}{id}{}{epoch}{}",
        &GEO_1[..2],
        &GEO_1[7..18],
        &GEO_1[32..68]
    );
    let line2 = format!("{}{id}{}", &GEO_2[..2], &GEO_2[7..68]);
    format!(
        "SAT {norad}\n{line1}{}\n{line2}{}\n",
        checksum(&line1),
        checksum(&line2)
    )
}

fn platform() -> Platform {
    Platform::from_description(
        PlatformDescription::from_identification(
            PlatformInfo::new(None, None, "x86_64", None),
            OsFamily::Linux,
        ),
        &ProfileOverrides::new(),
    )
}

struct Fixture {
    app: Router,
    _dir: tempfile::TempDir,
}

fn station(latitude: f64, longitude: f64) -> Station {
    Station {
        latitude: Some(Real(latitude)),
        longitude: Some(Real(longitude)),
        ..Station::default()
    }
}

fn operator(
    id: &str,
    orbit: &str,
    longitude: Option<f64>,
    norad: Option<u64>,
) -> PointingSatellite {
    PointingSatellite {
        id: id.to_owned(),
        name: id.to_owned(),
        orbit: orbit.to_owned(),
        longitude_degrees: longitude.map(Real),
        norad_id: norad,
        notes: None,
    }
}

fn fixture(settings: impl FnOnce(&mut Settings)) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = Database::open_config(
        &swr_config::Database::default(),
        dir.path(),
        DatabaseOptions::default(),
        &threads,
        EventBus::new(),
    );
    assert_eq!(database.state(), StandardState::Running);
    let mut value = Settings::default();
    settings(&mut value);
    let config = Arc::new(ConfigManager::new(value, EventBus::new()));
    let context = ApiContext::new(
        BuildInfo::new("0.1.0", 1, "abc1234", BuildKind::Local, None),
        platform(),
        SystemStatus::new(StandardState::Running, UNIX_EPOCH),
        UNIX_EPOCH,
        Arc::new(NoAssets),
        AccessPolicy::loopback(),
        EventBus::new(),
    )
    .with_config(ConfigServices::new(config, None))
    .with_satellites(Arc::new(SatelliteManager::new(Catalog::builtin())))
    .with_orbital(database, None);
    Fixture {
        app: router(context),
        _dir: dir,
    }
}

async fn send(
    app: &Router,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, "localhost:8787")
        .header(header::ORIGIN, "http://localhost:8787");
    let body = match body {
        Some(value) => {
            request = request.header(header::CONTENT_TYPE, "application/json");
            Body::from(value.to_string())
        }
        None => Body::empty(),
    };
    let response = app
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 22)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn circular_difference(a: f64, b: f64) -> f64 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

#[tokio::test]
async fn the_station_must_be_registered_the_satellite_named_and_known() {
    let f = fixture(|_| {});
    let (status, body) = send(
        &f.app,
        Method::GET,
        &format!("{POINTING_PATH}?satellite=goes-16"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "pointing.station_not_registered");

    let f = fixture(|s| s.antenna.station = station(0.0, -60.0));
    let (status, body) = send(&f.app, Method::GET, POINTING_PATH, None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "pointing.no_target");
    let (status, body) = send(
        &f.app,
        Method::GET,
        &format!("{POINTING_PATH}?satellite=nope"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"]["code"], "pointing.unknown_satellite");
    for query in [
        "?satellite=",
        "?source=sky",
        "?at=tomorrow",
        "?foo=1",
        "?satellite=a&satellite=b",
        "?at=2026-11-19T12%3A0",
    ] {
        let (status, body) = send(
            &f.app,
            Method::GET,
            &format!("{POINTING_PATH}{query}"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}: {body}");
        assert_eq!(body["error"]["code"], "pointing.invalid_query", "{query}");
    }
}

#[tokio::test]
async fn the_target_is_used_when_no_satellite_is_named_and_the_nominal_position_is_labelled() {
    let f = fixture(|s| {
        s.antenna.station = station(0.0, -60.0);
        s.antenna.pointing = Pointing {
            target: Some("goes-19".to_owned()),
            ..Pointing::default()
        };
    });
    let (status, body) = send(&f.app, Method::GET, POINTING_PATH, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["satellite"]["id"], "goes-19");
    assert_eq!(body["position"]["source"], "nominal");
    assert!(body["position"]["elements"].is_null());
    let longitude = body["position"]["nominalLongitudeDeg"].as_f64().unwrap();
    // GOES-19 is west of -60 degrees: from an equatorial station the azimuth is due west.
    assert!(longitude < -60.0, "{longitude}");
    assert!(circular_difference(body["azimuth"]["trueDeg"].as_f64().unwrap(), 270.0) < 1e-6);
    assert_eq!(body["azimuth"]["defined"], true);
    assert!(body["azimuth"]["magneticDeg"].is_null());
    assert!(body["magneticDeclination"].is_null());
    let range = body["rangeKm"].as_f64().unwrap();
    assert!((35_786.0..41_700.0).contains(&range), "{range}");
    // The location of the station is not part of the answer.
    assert!(!body.to_string().contains("-60"), "{body}");
}

#[tokio::test]
async fn the_magnetic_azimuth_applies_the_operators_declination_and_names_its_source() {
    let f = fixture(|s| {
        s.antenna.station = station(0.0, -60.0);
        s.antenna.pointing = Pointing {
            magnetic_declination_deg: Some(Real(-21.5)),
            magnetic_declination_source: Some("NOAA calculator, 2026-11-19".to_owned()),
            ..Pointing::default()
        };
    });
    let (_, body) = send(
        &f.app,
        Method::GET,
        &format!("{POINTING_PATH}?satellite=goes-19"),
        None,
    )
    .await;
    // True 270, declination -21.5 (magnetic north west of true north): the compass reads 291.5.
    assert!(
        (body["azimuth"]["magneticDeg"].as_f64().unwrap() - 291.5).abs() < 1e-6,
        "{body}"
    );
    assert_eq!(body["magneticDeclination"]["deg"], -21.5);
    assert_eq!(
        body["magneticDeclination"]["source"],
        "NOAA calculator, 2026-11-19"
    );

    let f = fixture(|s| {
        s.antenna.station = station(0.0, -60.0);
        s.antenna.pointing.magnetic_declination_deg = Some(Real(12.0));
    });
    let (_, body) = send(
        &f.app,
        Method::GET,
        &format!("{POINTING_PATH}?satellite=goes-19"),
        None,
    )
    .await;
    assert!((body["azimuth"]["magneticDeg"].as_f64().unwrap() - 258.0).abs() < 1e-6);
    assert_eq!(body["magneticDeclination"]["source"], "operator input");
}

#[tokio::test]
async fn the_azimuth_in_the_southern_hemisphere_agrees_with_the_closed_form() {
    // Sao Paulo area to an operator satellite at -75 degrees: north of west.
    let f = fixture(|s| {
        s.antenna.station = station(-23.5, -46.6);
        s.antenna.pointing.satellites =
            vec![operator("geo-75w", "geostationary", Some(-75.0), None)];
    });
    let (status, body) = send(
        &f.app,
        Method::GET,
        &format!("{POINTING_PATH}?satellite=geo-75w"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let delta = -75.0_f64 - -46.6;
    let spherical = 360.0
        - (delta.abs().to_radians().tan() / 23.5_f64.to_radians().sin())
            .atan()
            .to_degrees();
    let azimuth = body["azimuth"]["trueDeg"].as_f64().unwrap();
    assert!(
        circular_difference(azimuth, spherical) < 0.25,
        "{azimuth} vs {spherical}"
    );
    assert_eq!(body["satellite"]["kind"], "operator");
}

#[tokio::test]
async fn the_azimuth_is_absent_under_the_satellite() {
    let f = fixture(|s| {
        s.antenna.station = station(0.0, -75.0);
        s.antenna.pointing.satellites = vec![operator("above", "geostationary", Some(-75.0), None)];
        s.antenna.pointing.magnetic_declination_deg = Some(Real(5.0));
    });
    let (status, body) = send(
        &f.app,
        Method::GET,
        &format!("{POINTING_PATH}?satellite=above"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["azimuth"]["defined"], false);
    assert!(body["azimuth"]["trueDeg"].is_null());
    assert!(body["azimuth"]["magneticDeg"].is_null());
    assert!((body["rangeKm"].as_f64().unwrap() - 35_786.033).abs() < 0.01);
}

#[tokio::test]
async fn another_orbit_needs_stored_elements_and_the_position_is_labelled_orbital() {
    let f = fixture(|s| {
        s.antenna.station = station(45.0, -75.0);
        s.antenna.pointing.satellites = vec![operator("leo-1", "other", None, Some(25544))];
    });
    let (status, body) = send(
        &f.app,
        Method::GET,
        &format!("{POINTING_PATH}?satellite=leo-1"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "pointing.no_position");
    let (_, body) = send(
        &f.app,
        Method::GET,
        &format!("{POINTING_PATH}?satellite=leo-1&source=orbital"),
        None,
    )
    .await;
    assert_eq!(body["error"]["code"], "pointing.no_orbital_elements");
    let (_, body) = send(
        &f.app,
        Method::GET,
        &format!("{POINTING_PATH}?satellite=leo-1&source=nominal"),
        None,
    )
    .await;
    assert_eq!(body["error"]["code"], "pointing.no_position");

    let (status, _) = send(
        &f.app,
        Method::POST,
        ORBITAL_UPLOAD_PATH,
        Some(json!({ "format": "tle", "text": tle(25544, 0.5) })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = send(
        &f.app,
        Method::GET,
        &format!("{POINTING_PATH}?satellite=leo-1"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["position"]["source"], "orbital");
    assert!(body["position"]["nominalLongitudeDeg"].is_null());
    let elements = &body["position"]["elements"];
    assert_eq!(elements["noradId"], 25544);
    assert_eq!(elements["ageState"], "fresh");
    assert_eq!(elements["source"], "upload");
    assert!(elements["epoch"].is_string());
    assert!(body["warnings"].as_array().unwrap().is_empty());
    assert!(body["rangeKm"].as_f64().unwrap() > 30_000.0);
}

#[tokio::test]
async fn old_elements_are_flagged_and_a_built_in_geostationary_satellite_prefers_them() {
    let f = fixture(|s| s.antenna.station = station(0.0, -60.0));
    send(
        &f.app,
        Method::POST,
        ORBITAL_UPLOAD_PATH,
        Some(json!({ "format": "tle", "text": tle(60133, 10.0) })),
    )
    .await;
    let (status, body) = send(
        &f.app,
        Method::GET,
        &format!("{POINTING_PATH}?satellite=goes-19"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["position"]["source"], "orbital");
    assert_eq!(body["position"]["elements"]["ageState"], "warning");
    assert_eq!(body["warnings"], json!(["pointing.elements_old"]));
    // Nominal can still be asked for.
    let (_, nominal) = send(
        &f.app,
        Method::GET,
        &format!("{POINTING_PATH}?satellite=goes-19&source=nominal"),
        None,
    )
    .await;
    assert_eq!(nominal["position"]["source"], "nominal");
    assert!(nominal["warnings"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn a_time_with_escaped_colons_is_read_and_echoed() {
    let f = fixture(|s| s.antenna.station = station(0.0, -60.0));
    let (status, body) = send(
        &f.app,
        Method::GET,
        &format!("{POINTING_PATH}?satellite=goes-19&at=2026-11-19T12%3A00%3A00Z"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["time"], "2026-11-19T12:00:00.000Z");
    // The same escape works on the orbital position resource.
    send(
        &f.app,
        Method::POST,
        ORBITAL_UPLOAD_PATH,
        Some(json!({ "format": "tle", "text": tle(60133, 0.5) })),
    )
    .await;
    let (status, body) = send(
        &f.app,
        Method::GET,
        "/api/v1/antenna/orbital/60133/position?at=2099-01-01T00%3A00%3A00Z",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "orbital.time_out_of_range");
}

#[tokio::test]
async fn the_resource_needs_the_configuration() {
    let context = ApiContext::new(
        BuildInfo::new("0.1.0", 1, "abc1234", BuildKind::Local, None),
        platform(),
        SystemStatus::new(StandardState::Running, UNIX_EPOCH),
        UNIX_EPOCH,
        Arc::new(NoAssets),
        AccessPolicy::loopback(),
        EventBus::new(),
    );
    let (status, body) = send(&router(context), Method::GET, POINTING_PATH, None).await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{body}");
}

// ---- task 112: elevation, refraction, visibility and skew ---------------------------------------

#[tokio::test]
async fn the_elevation_of_a_satellite_on_the_equator_is_exact_and_geometric_by_default() {
    let f = fixture(|s| {
        s.antenna.station = station(0.0, -60.0);
        s.antenna.pointing.satellites =
            vec![operator("geo-90w", "geostationary", Some(-90.0), None)];
    });
    let (status, body) = send(
        &f.app,
        Method::GET,
        &format!("{POINTING_PATH}?satellite=geo-90w"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // 30 degrees of arc on the equator: tan(el) = (cos 30 - a / R) / sin 30.
    let expected = ((30.0_f64.to_radians().cos() - 6_378.137 / 42_164.17)
        / 30.0_f64.to_radians().sin())
    .atan()
    .to_degrees();
    let elevation = &body["elevation"];
    assert!(
        (elevation["geometricDeg"].as_f64().unwrap() - expected).abs() < 1e-6,
        "{body}"
    );
    assert!(elevation["apparentDeg"].is_null());
    assert_eq!(elevation["usedDeg"], elevation["geometricDeg"]);
    assert_eq!(elevation["refraction"]["enabled"], false);
    assert!(
        elevation["refraction"]["model"]
            .as_str()
            .unwrap()
            .contains("Saemundsson")
    );
    assert!(elevation["refraction"]["deg"].as_f64().unwrap() > 0.0);
    assert_eq!(body["visibility"]["state"], "visible");
    assert_eq!(body["visibility"]["maskDeg"], 0.0);
    assert_eq!(body["visibility"]["lowElevationWarning"], false);
    assert_eq!(body["visibility"]["lowElevationThresholdDeg"], 10.0);
}

#[tokio::test]
async fn the_refraction_correction_is_applied_only_when_the_operator_turns_it_on() {
    // A satellite 80 degrees of arc away is about 1.2 degrees above the horizon on the equator.
    let off = fixture(|s| {
        s.antenna.station = station(0.0, 0.0);
        s.antenna.pointing.satellites = vec![operator("far", "geostationary", Some(80.0), None)];
    });
    let on = fixture(|s| {
        s.antenna.station = station(0.0, 0.0);
        s.antenna.pointing.satellites = vec![operator("far", "geostationary", Some(80.0), None)];
        s.antenna.pointing.refraction = Some(true);
    });
    let (_, a) = send(
        &off.app,
        Method::GET,
        &format!("{POINTING_PATH}?satellite=far"),
        None,
    )
    .await;
    let (_, b) = send(
        &on.app,
        Method::GET,
        &format!("{POINTING_PATH}?satellite=far"),
        None,
    )
    .await;
    let geometric = a["elevation"]["geometricDeg"].as_f64().unwrap();
    assert!((0.5..3.0).contains(&geometric), "{geometric}");
    assert_eq!(
        b["elevation"]["geometricDeg"],
        a["elevation"]["geometricDeg"]
    );
    let correction = b["elevation"]["refraction"]["deg"].as_f64().unwrap();
    assert!((0.2..0.5).contains(&correction), "{correction}");
    assert_eq!(b["elevation"]["refraction"]["enabled"], true);
    let apparent = b["elevation"]["apparentDeg"].as_f64().unwrap();
    assert!((apparent - (geometric + correction)).abs() < 1e-9);
    assert_eq!(b["elevation"]["usedDeg"].as_f64().unwrap(), apparent);
    // Low: visible but under 10 degrees.
    assert_eq!(b["visibility"]["lowElevationWarning"], true);
}

#[tokio::test]
async fn the_visibility_has_three_states_and_follows_the_mask() {
    let satellites = vec![
        operator("near", "geostationary", Some(40.0), None),
        operator("edge", "geostationary", Some(79.0), None),
        operator("behind", "geostationary", Some(-170.0), None),
    ];
    let with_mask = |mask: Option<f64>| {
        let satellites = satellites.clone();
        fixture(move |s| {
            s.antenna.station = station(0.0, 0.0);
            s.antenna.pointing.satellites = satellites;
            s.antenna.pointing.elevation_mask_deg = mask.map(Real);
        })
    };
    let none = with_mask(None);
    let masked = with_mask(Some(20.0));
    let get = |f: &Fixture, id: &str| {
        let path = format!("{POINTING_PATH}?satellite={id}");
        let app = f.app.clone();
        async move { send(&app, Method::GET, &path, None).await.1 }
    };
    assert_eq!(get(&none, "near").await["visibility"]["state"], "visible");
    assert_eq!(get(&none, "edge").await["visibility"]["state"], "visible");
    assert_eq!(
        get(&none, "edge").await["visibility"]["lowElevationWarning"],
        true
    );
    let behind = get(&none, "behind").await;
    assert_eq!(behind["visibility"]["state"], "belowHorizon");
    assert_eq!(behind["visibility"]["lowElevationWarning"], false);
    assert!(behind["elevation"]["geometricDeg"].as_f64().unwrap() < 0.0);
    // With a 20 degree mask the nearer one stays visible and the low one is under the mask.
    assert_eq!(get(&masked, "near").await["visibility"]["state"], "visible");
    let edge = get(&masked, "edge").await;
    assert_eq!(edge["visibility"]["state"], "belowMask");
    assert_eq!(edge["visibility"]["maskDeg"], 20.0);
    assert_eq!(edge["visibility"]["lowElevationWarning"], false);
    assert_eq!(
        get(&masked, "behind").await["visibility"]["state"],
        "belowHorizon"
    );
}

#[tokio::test]
async fn the_skew_is_given_for_a_geostationary_satellite_with_its_sign() {
    let f = fixture(|s| s.antenna.station = station(45.0, 0.0));
    // GOES-19 is far west of this station: a negative skew in the northern hemisphere, and the
    // profile says the polarization is linear.
    let (status, body) = send(
        &f.app,
        Method::GET,
        &format!("{POINTING_PATH}?satellite=goes-19"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["skew"]["state"], "available");
    assert!(body["skew"]["reason"].is_null());
    assert!(body["skew"]["polarization"].is_string());
    assert!(body["skew"]["deg"].as_f64().unwrap() < -20.0, "{body}");

    // The closed form for an operator satellite east of the station: atan(sin d / tan phi).
    let east = fixture(|s| {
        s.antenna.station = station(45.0, 0.0);
        s.antenna.pointing.satellites = vec![operator("e", "geostationary", Some(30.0), None)];
    });
    let (_, body) = send(
        &east.app,
        Method::GET,
        &format!("{POINTING_PATH}?satellite=e"),
        None,
    )
    .await;
    let closed = (30.0_f64.to_radians().sin() / 45.0_f64.to_radians().tan())
        .atan()
        .to_degrees();
    let skew = body["skew"]["deg"].as_f64().unwrap();
    assert!((skew - closed).abs() < 0.5, "{skew} vs {closed}");
    assert!(body["skew"]["polarization"].is_null());
}

#[tokio::test]
async fn the_skew_is_not_applicable_to_another_orbit_and_unavailable_at_the_zenith() {
    let f = fixture(|s| {
        s.antenna.station = station(0.0, -75.0);
        s.antenna.pointing.satellites = vec![
            operator("above", "geostationary", Some(-75.0), None),
            operator("leo-1", "other", None, Some(25544)),
        ];
    });
    let (_, above) = send(
        &f.app,
        Method::GET,
        &format!("{POINTING_PATH}?satellite=above"),
        None,
    )
    .await;
    assert_eq!(above["skew"]["state"], "unavailable");
    assert_eq!(above["skew"]["reason"], "atZenith");
    assert!(above["skew"]["deg"].is_null());
    assert!((above["elevation"]["geometricDeg"].as_f64().unwrap() - 90.0).abs() < 1e-6);
    send(
        &f.app,
        Method::POST,
        ORBITAL_UPLOAD_PATH,
        Some(json!({ "format": "tle", "text": tle(25544, 0.5) })),
    )
    .await;
    let (status, leo) = send(
        &f.app,
        Method::GET,
        &format!("{POINTING_PATH}?satellite=leo-1"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{leo}");
    assert_eq!(leo["skew"]["state"], "notApplicable");
    assert_eq!(leo["skew"]["reason"], "notGeostationary");
}

#[tokio::test]
async fn the_offer_names_the_best_satellite_and_the_reason_of_the_others() {
    let f = fixture(|s| s.antenna.station = station(-23.55, -46.63));
    let (status, body) = send(&f.app, Method::GET, SATELLITE_OFFER_PATH, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["located"], true);
    assert_eq!(body["best"], "goes-19");
    let first = &body["satellites"][0];
    assert_eq!(first["id"], "goes-19");
    assert_eq!(first["receivable"], true);
    assert!(first["reason"].is_null());
    assert_eq!(first["needsClearHorizon"], false);
    let elevation = first["elevationDeg"].as_f64().unwrap();
    assert!((47.0..49.0).contains(&elevation), "{elevation}");
    assert_eq!(body["satellites"][1]["reason"], "belowHorizon");
    // The place of the station is never part of the answer.
    assert!(!body.to_string().contains("46.63"), "{body}");

    let f = fixture(|_| {});
    let (status, body) = send(&f.app, Method::GET, SATELLITE_OFFER_PATH, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["located"], false);
    assert!(body["best"].is_null());
    assert!(body["satellites"][0]["elevationDeg"].is_null());
}

#[tokio::test]
async fn the_page_on_the_computer_knows_when_the_phone_is_open() {
    let f = fixture(|_| {});
    let (status, body) = send(&f.app, Method::GET, ALIGNMENT_PHONE_PATH, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({ "connected": false }));
    let (status, _) = send(&f.app, Method::POST, ALIGNMENT_PHONE_PATH, Some(json!({}))).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, body) = send(&f.app, Method::GET, ALIGNMENT_PHONE_PATH, None).await;
    assert_eq!(body, json!({ "connected": true }));
}
