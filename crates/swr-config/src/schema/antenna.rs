// SPDX-License-Identifier: GPL-3.0-or-later

//! `antenna` section (task 107): the station record. A station is **registered** only when its
//! latitude and longitude are both present; nothing is invented, so the default is an empty
//! object. The antenna record (task 108) is in `antenna_unit`.

use serde::{Serialize, Serializer};
use serde_json::Value;

use super::sdr::Real;

/// Longest station name, in characters.
pub const MAX_STATION_NAME_CHARS: usize = 64;
/// Longest time zone name, in bytes (an IANA name such as `America/Argentina/Buenos_Aires`).
pub const MAX_STATION_TIME_ZONE_BYTES: usize = 64;
/// Longest equipment notes, in characters.
pub const MAX_STATION_NOTES_CHARS: usize = 500;
/// Lowest accepted altitude, in meters.
pub const MIN_STATION_ALTITUDE_M: f64 = -500.0;
/// Highest accepted altitude, in meters.
pub const MAX_STATION_ALTITUDE_M: f64 = 9000.0;

/// What the altitude is measured from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AltitudeReference {
    /// Mean sea level (what a map or a phone usually reports).
    #[default]
    MeanSeaLevel,
    /// The WGS84 ellipsoid (what a GNSS receiver reports before the geoid correction).
    Ellipsoid,
}

impl AltitudeReference {
    /// Every canonical name.
    pub const NAMES: [&'static str; 2] = ["msl", "ellipsoid"];

    /// Canonical name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::MeanSeaLevel => "msl",
            Self::Ellipsoid => "ellipsoid",
        }
    }

    /// The reference with this name (case-insensitive).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text.to_ascii_lowercase().as_str() {
            "msl" => Some(Self::MeanSeaLevel),
            "ellipsoid" => Some(Self::Ellipsoid),
            _ => None,
        }
    }
}

impl Serialize for AltitudeReference {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

/// Whether `text` has the form of an IANA time zone name: letters, digits and `_ + - /`, with no
/// empty part. Whether the zone exists is decided by the browser that shows it.
#[must_use]
pub fn is_time_zone_name(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_STATION_TIME_ZONE_BYTES
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'+' | b'-' | b'/'))
        && text.split('/').all(|part| !part.is_empty())
}

/// `antenna.station`: the station record. Every key is optional. The location is personal data:
/// the `Debug` output only says whether the station is registered, so no log line or error that
/// formats the settings can carry a coordinate.
#[derive(Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Station {
    /// Display name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Latitude in decimal degrees (WGS84), -90 to 90, north positive.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latitude: Option<Real>,
    /// Longitude in decimal degrees (WGS84), -180 to 180, east positive.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub longitude: Option<Real>,
    /// Altitude in meters, measured from `altitude_reference`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub altitude_m: Option<Real>,
    /// What the altitude is measured from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub altitude_reference: Option<AltitudeReference>,
    /// IANA time zone name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    /// Equipment notes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

/// The location of a registered station, for the pointing calculations (tasks 111 and 112).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StationLocation {
    /// Latitude in decimal degrees (WGS84).
    pub latitude_deg: f64,
    /// Longitude in decimal degrees (WGS84).
    pub longitude_deg: f64,
    /// Altitude in meters, when the station states one.
    pub altitude_m: Option<f64>,
    /// What the altitude is measured from.
    pub altitude_reference: AltitudeReference,
}

impl std::fmt::Debug for Station {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Station")
            .field("registered", &self.is_registered())
            .finish_non_exhaustive()
    }
}

impl Station {
    /// The location of the station, or `None` while it is not registered (no latitude or no
    /// longitude). The calculations never assume a location.
    #[must_use]
    pub fn location(&self) -> Option<StationLocation> {
        Some(StationLocation {
            latitude_deg: self.latitude?.0,
            longitude_deg: self.longitude?.0,
            altitude_m: self.altitude_m.map(|a| a.0),
            altitude_reference: self.altitude_reference.unwrap_or_default(),
        })
    }

    /// Whether the station has a location.
    #[must_use]
    pub fn is_registered(&self) -> bool {
        self.location().is_some()
    }
}

/// `antenna` section.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Antenna {
    /// The station record.
    pub station: Station,
    /// The antenna record (task 108).
    #[serde(rename = "antenna")]
    pub unit: super::antenna_unit::AntennaUnit,
    /// The satellite to point at and the operator's own satellites (task 109).
    pub pointing: super::pointing::Pointing,
    /// The orbital elements sources and their refresh (task 110).
    pub orbital_data: super::orbital::OrbitalData,
}

impl Antenna {
    /// The location of the registered station, if any: the typed accessor of the pointing
    /// calculations.
    #[must_use]
    pub fn station_location(&self) -> Option<StationLocation> {
        self.station.location()
    }
}

/// The `station` object of a document that passed the field rules. `None` when a value cannot be
/// read (the caller treats it as an error).
pub(crate) fn station_from_value(value: &Value) -> Option<Station> {
    let object = value.as_object()?;
    let real = |key: &str| -> Option<Option<Real>> {
        match object.get(key) {
            None => Some(None),
            Some(v) => Some(Some(Real(v.as_f64()?))),
        }
    };
    let text = |key: &str| -> Option<Option<String>> {
        match object.get(key) {
            None => Some(None),
            Some(v) => Some(Some(v.as_str()?.to_owned())),
        }
    };
    Some(Station {
        name: text("name")?,
        latitude: real("latitude")?,
        longitude: real("longitude")?,
        altitude_m: real("altitudeM")?,
        altitude_reference: match object.get("altitudeReference") {
            None => None,
            Some(v) => Some(AltitudeReference::parse(v.as_str()?)?),
        },
        time_zone: text("timeZone")?,
        notes: text("notes")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_an_empty_object_and_no_location() {
        assert_eq!(
            serde_json::to_value(Antenna::default()).unwrap(),
            serde_json::json!({ "station": {}, "antenna": {}, "pointing": {}, "orbitalData": {} })
        );
        assert!(Antenna::default().station_location().is_none());
    }

    #[test]
    fn a_station_is_read_and_written_with_its_keys() {
        let value = serde_json::json!({
            "name": "Home", "latitude": -23.5, "longitude": -46.6, "altitudeM": 760.0,
            "altitudeReference": "ellipsoid", "timeZone": "America/Sao_Paulo", "notes": "dish"
        });
        let station = station_from_value(&value).unwrap();
        assert_eq!(serde_json::to_value(&station).unwrap(), value);
        let location = station.location().unwrap();
        assert!((location.latitude_deg + 23.5).abs() < 1e-12);
        assert_eq!(location.altitude_reference, AltitudeReference::Ellipsoid);
    }

    #[test]
    fn a_station_without_both_coordinates_has_no_location() {
        let only_latitude = station_from_value(&serde_json::json!({ "latitude": 1.0 })).unwrap();
        assert!(!only_latitude.is_registered());
        let named = station_from_value(&serde_json::json!({ "name": "x" })).unwrap();
        assert!(named.location().is_none());
        assert!(station_from_value(&serde_json::json!({ "latitude": "1" })).is_none());
    }

    #[test]
    fn the_debug_output_never_carries_the_location() {
        let station = station_from_value(
            &serde_json::json!({ "name": "Home", "latitude": -23.5512, "longitude": -46.6333, "notes": "secret dish" }),
        )
        .unwrap();
        let text = format!(
            "{station:?} {:?}",
            Antenna {
                station: station.clone(),
                ..Antenna::default()
            }
        );
        assert!(text.contains("registered: true"), "{text}");
        for leaked in ["23.55", "46.63", "Home", "secret"] {
            assert!(!text.contains(leaked), "{text}");
        }
    }

    #[test]
    fn time_zone_names_have_the_iana_form() {
        assert!(is_time_zone_name("UTC"));
        assert!(is_time_zone_name("America/Argentina/Buenos_Aires"));
        assert!(is_time_zone_name("Etc/GMT+3"));
        assert!(!is_time_zone_name(""));
        assert!(!is_time_zone_name("a//b"));
        assert!(!is_time_zone_name("/UTC"));
        assert!(!is_time_zone_name("Sao Paulo"));
        assert!(!is_time_zone_name(
            &"a".repeat(MAX_STATION_TIME_ZONE_BYTES + 1)
        ));
    }
}
