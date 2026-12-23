// SPDX-License-Identifier: GPL-3.0-or-later

//! `antenna.pointing` (task 109): the satellite the antenna is pointed at and the satellites the
//! operator defines for pointing only. Built-in satellites come from the profiles of
//! `swr-satellite`; this record stores only the identifier of the target and the operator's own
//! entries, so nothing is invented and the default is an empty object.

use serde::Serialize;
use serde_json::Value;

use super::sdr::Real;

/// Orbit kinds of an operator satellite: a fixed longitude, or any other orbit (found from its
/// NORAD catalog number).
pub const POINTING_ORBITS: [&str; 2] = ["geostationary", "other"];
/// Most operator satellites.
pub const MAX_POINTING_SATELLITES: usize = 16;
/// Longest name, in characters.
pub const MAX_POINTING_NAME_CHARS: usize = 64;
/// Longest notes, in characters.
pub const MAX_POINTING_NOTES_CHARS: usize = 500;
/// Longest source text of the magnetic declination, in characters.
pub const MAX_DECLINATION_SOURCE_CHARS: usize = 100;
/// Largest magnetic declination magnitude accepted, in degrees.
pub const MAX_DECLINATION_DEG: f64 = 180.0;
/// Largest elevation mask, degrees.
pub const MAX_ELEVATION_MASK_DEG: f64 = 60.0;
/// Largest NORAD catalog number (nine digits).
pub const MAX_POINTING_NORAD_ID: u64 = 999_999_999;
/// Default window of the pass prediction, hours (task 208).
pub const DEFAULT_PASS_WINDOW_HOURS: u64 = 48;
/// Shortest window of the pass prediction, hours.
pub const MIN_PASS_WINDOW_HOURS: u64 = 1;
/// Longest window of the pass prediction, hours (seven days: orbital elements age quickly).
pub const MAX_PASS_WINDOW_HOURS: u64 = 168;
/// Most points of the horizon mask.
pub const MAX_HORIZON_MASK_POINTS: usize = 36;
/// Highest elevation of a horizon mask point, degrees.
pub const MAX_HORIZON_MASK_ELEVATION_DEG: f64 = 60.0;

/// One point of the horizon mask: the elevation of the obstructions in one direction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HorizonMaskPoint {
    /// True azimuth, degrees from 0 (inclusive) to 360 (exclusive).
    pub azimuth_deg: Real,
    /// Elevation of the obstruction, degrees from 0 to 60.
    pub elevation_deg: Real,
}

/// A satellite the operator defines for pointing only: it has no reception plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PointingSatellite {
    /// Identifier: lowercase letters, digits and hyphens.
    pub id: String,
    /// Display name.
    pub name: String,
    /// One of [`POINTING_ORBITS`].
    pub orbit: String,
    /// Longitude in degrees, east positive, -180 to 180: required for a geostationary satellite.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub longitude_degrees: Option<Real>,
    /// NORAD catalog number: required for any other orbit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub norad_id: Option<u64>,
    /// Notes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

/// `antenna.pointing`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pointing {
    /// Identifier of the satellite to point at: a built-in profile or an operator satellite.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// The operator's satellites.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub satellites: Vec<PointingSatellite>,
    /// Magnetic declination at the station, degrees, east positive (task 111): the angle from true
    /// north to magnetic north, as the operator read it from a source. No model is built in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub magnetic_declination_deg: Option<Real>,
    /// Where the operator took the declination from (a calculator and its date, a map).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub magnetic_declination_source: Option<String>,
    /// Elevation under which a satellite is not counted as visible, degrees from 0 to 60 (task
    /// 112); absent means 0, the horizon.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elevation_mask_deg: Option<Real>,
    /// Whether the atmospheric refraction is added to the elevation (default: no).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refraction: Option<bool>,
    /// Window of the pass prediction, hours from 1 to 168 (task 208); absent means 48.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pass_window_hours: Option<u64>,
    /// Elevation a predicted pass must clear, degrees from 0 to 60; absent means the elevation
    /// mask.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pass_min_elevation_deg: Option<Real>,
    /// The obstructions around the station, up to 36 points joined by straight lines around the
    /// circle; empty means none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub horizon_mask: Vec<HorizonMaskPoint>,
}

impl Pointing {
    /// The elevation mask in force, degrees (0 when none is set).
    #[must_use]
    pub fn elevation_mask(&self) -> f64 {
        self.elevation_mask_deg.map_or(0.0, |mask| mask.0)
    }

    /// Whether the refraction correction is on (default: off).
    #[must_use]
    pub fn refraction_enabled(&self) -> bool {
        self.refraction.unwrap_or(false)
    }

    /// The window of the pass prediction in force, hours.
    #[must_use]
    pub fn pass_window(&self) -> u64 {
        self.pass_window_hours.unwrap_or(DEFAULT_PASS_WINDOW_HOURS)
    }

    /// The minimum elevation of a predicted pass in force, degrees: its own value, else the
    /// elevation mask.
    #[must_use]
    pub fn pass_min_elevation(&self) -> f64 {
        self.pass_min_elevation_deg
            .map_or_else(|| self.elevation_mask(), |value| value.0)
    }
}

/// The `pointing` object of a document that passed the field rules; `None` when a value cannot be
/// read (the caller treats it as an error).
pub(crate) fn pointing_from_value(value: &Value) -> Option<Pointing> {
    let object = value.as_object()?;
    let target = match object.get("target") {
        None => None,
        Some(v) => Some(v.as_str()?.to_owned()),
    };
    let satellites = match object.get("satellites") {
        None => Vec::new(),
        Some(list) => list
            .as_array()?
            .iter()
            .map(|item| {
                let item = item.as_object()?;
                let text = |key: &str| -> Option<Option<String>> {
                    match item.get(key) {
                        None => Some(None),
                        Some(v) => Some(Some(v.as_str()?.to_owned())),
                    }
                };
                Some(PointingSatellite {
                    id: item.get("id")?.as_str()?.to_owned(),
                    name: item.get("name")?.as_str()?.to_owned(),
                    orbit: item.get("orbit")?.as_str()?.to_owned(),
                    longitude_degrees: match item.get("longitudeDegrees") {
                        None => None,
                        Some(v) => Some(Real(v.as_f64()?)),
                    },
                    norad_id: match item.get("noradId") {
                        None => None,
                        Some(v) => Some(v.as_u64()?),
                    },
                    notes: text("notes")?,
                })
            })
            .collect::<Option<Vec<_>>>()?,
    };
    let magnetic_declination_deg = match object.get("magneticDeclinationDeg") {
        None => None,
        Some(v) => Some(Real(v.as_f64()?)),
    };
    let magnetic_declination_source = match object.get("magneticDeclinationSource") {
        None => None,
        Some(v) => Some(v.as_str()?.to_owned()),
    };
    let elevation_mask_deg = match object.get("elevationMaskDeg") {
        None => None,
        Some(v) => Some(Real(v.as_f64()?)),
    };
    let refraction = match object.get("refraction") {
        None => None,
        Some(v) => Some(v.as_bool()?),
    };
    let pass_window_hours = match object.get("passWindowHours") {
        None => None,
        Some(v) => Some(v.as_u64()?),
    };
    let pass_min_elevation_deg = match object.get("passMinElevationDeg") {
        None => None,
        Some(v) => Some(Real(v.as_f64()?)),
    };
    let horizon_mask = match object.get("horizonMask") {
        None => Vec::new(),
        Some(list) => list
            .as_array()?
            .iter()
            .map(|item| {
                let item = item.as_object()?;
                Some(HorizonMaskPoint {
                    azimuth_deg: Real(item.get("azimuthDeg")?.as_f64()?),
                    elevation_deg: Real(item.get("elevationDeg")?.as_f64()?),
                })
            })
            .collect::<Option<Vec<_>>>()?,
    };
    Some(Pointing {
        target,
        satellites,
        magnetic_declination_deg,
        magnetic_declination_source,
        elevation_mask_deg,
        refraction,
        pass_window_hours,
        pass_min_elevation_deg,
        horizon_mask,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_is_read_and_written_with_its_keys() {
        let value = serde_json::json!({
            "target": "my-sat",
            "satellites": [
                { "id": "my-sat", "name": "My satellite", "orbit": "geostationary",
                  "longitudeDegrees": -63.5, "notes": "n" },
                { "id": "leo-1", "name": "Leo", "orbit": "other", "noradId": 25544 }
            ]
        });
        let pointing = pointing_from_value(&value).unwrap();
        assert_eq!(serde_json::to_value(&pointing).unwrap(), value);
        assert_eq!(pointing.satellites.len(), 2);
    }

    #[test]
    fn the_declination_is_read_and_written_with_its_source() {
        let value = serde_json::json!({
            "magneticDeclinationDeg": -21.5,
            "magneticDeclinationSource": "NOAA calculator, 2026-11-19"
        });
        let pointing = pointing_from_value(&value).unwrap();
        assert_eq!(pointing.magnetic_declination_deg, Some(Real(-21.5)));
        assert_eq!(serde_json::to_value(&pointing).unwrap(), value);
        assert!(
            pointing_from_value(&serde_json::json!({ "magneticDeclinationDeg": "x" })).is_none()
        );
    }

    #[test]
    fn the_mask_and_the_refraction_are_read_written_and_default_to_off() {
        let value = serde_json::json!({ "elevationMaskDeg": 5.0, "refraction": true });
        let pointing = pointing_from_value(&value).unwrap();
        assert_eq!(pointing.elevation_mask(), 5.0);
        assert!(pointing.refraction_enabled());
        assert_eq!(serde_json::to_value(&pointing).unwrap(), value);
        let none = Pointing::default();
        assert_eq!(none.elevation_mask(), 0.0);
        assert!(!none.refraction_enabled());
        assert!(pointing_from_value(&serde_json::json!({ "refraction": "yes" })).is_none());
        assert!(pointing_from_value(&serde_json::json!({ "elevationMaskDeg": "5" })).is_none());
    }

    #[test]
    fn the_pass_settings_are_read_written_and_default() {
        let value = serde_json::json!({
            "passWindowHours": 72,
            "passMinElevationDeg": 10.0,
            "horizonMask": [
                { "azimuthDeg": 0.0, "elevationDeg": 5.0 },
                { "azimuthDeg": 90.0, "elevationDeg": 20.0 }
            ]
        });
        let pointing = pointing_from_value(&value).unwrap();
        assert_eq!(pointing.pass_window(), 72);
        assert_eq!(pointing.pass_min_elevation(), 10.0);
        assert_eq!(pointing.horizon_mask.len(), 2);
        assert_eq!(serde_json::to_value(&pointing).unwrap(), value);
        let masked = pointing_from_value(&serde_json::json!({ "elevationMaskDeg": 7.0 })).unwrap();
        assert_eq!(masked.pass_window(), DEFAULT_PASS_WINDOW_HOURS);
        assert_eq!(masked.pass_min_elevation(), 7.0);
        assert!(
            pointing_from_value(&serde_json::json!({ "horizonMask": [{ "azimuthDeg": 1 }] }))
                .is_none()
        );
        assert!(pointing_from_value(&serde_json::json!({ "passWindowHours": 1.5 })).is_none());
    }

    #[test]
    fn the_default_is_empty_and_a_wrong_type_is_unreadable() {
        let empty = pointing_from_value(&serde_json::json!({})).unwrap();
        assert_eq!(empty, Pointing::default());
        assert_eq!(serde_json::to_value(&empty).unwrap(), serde_json::json!({}));
        assert!(pointing_from_value(&serde_json::json!({ "target": 1 })).is_none());
        assert!(pointing_from_value(&serde_json::json!({ "satellites": [{}] })).is_none());
        assert!(
            pointing_from_value(&serde_json::json!({
                "satellites": [{ "id": "a", "name": "A", "orbit": "other", "noradId": "1" }]
            }))
            .is_none()
        );
    }
}
