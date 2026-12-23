// SPDX-License-Identifier: GPL-3.0-or-later

//! The satellite profile contract: what a profile file says about one satellite, separately from
//! the protocol that decodes it. A profile names the protocol plugin of each transmission by
//! identifier and never copies protocol parameters.
//!
//! Every value that was checked against a technical source carries that source and the date of
//! the check ([`Verified`]); a profile that lacks them is not accepted.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use swr_config::{MAX_FREQUENCY_HZ, MIN_FREQUENCY_HZ, is_identifier};

/// Version of the profile file format this build writes and migrates to. Version 3 (task 291)
/// adds the transmission's `modeReference`.
pub const PROFILE_SCHEMA_VERSION: u64 = 3;
/// First version with the pointing fields `noradId` and `pointingNotes` (task 109).
pub const POINTING_SCHEMA_VERSION: u64 = 2;
/// Oldest version of the profile file format this build still reads. A version 1 file (task 165)
/// has no pointing fields and a version 1 or 2 file no transmission mode; each is read as a
/// version 3 profile with none of them set.
pub const MIN_PROFILE_SCHEMA_VERSION: u64 = 1;
/// Largest NORAD catalog number accepted (nine digits).
pub const MAX_NORAD_ID: u32 = 999_999_999;
/// Longest pointing notes, in characters.
pub const MAX_POINTING_NOTES_CHARS: usize = 500;
/// Largest profile file accepted, in bytes.
pub const MAX_PROFILE_BYTES: usize = 64 * 1024;
/// Most transmissions in one profile.
pub const MAX_TRANSMISSIONS: usize = 16;
/// Longest name, operator, source or reference, in characters.
pub const MAX_TEXT_CHARS: usize = 256;

/// A value with the technical source it was checked against and the date of the check.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Verified<T> {
    /// The value.
    pub value: T,
    /// Where the value was checked: a document or publication, in words a reader can find.
    #[serde(default)]
    pub source: String,
    /// Date of the check, `YYYY-MM-DD`.
    #[serde(default)]
    pub verified_on: String,
}

/// Operational status of a satellite's transmission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OperationalStatus {
    /// Transmitting what the profile describes.
    Transmitting,
    /// In orbit and healthy but not transmitting the described signal.
    Standby,
    /// Not transmitting.
    NotTransmitting,
    /// Retired from service.
    Decommissioned,
}

impl OperationalStatus {
    /// Whether the satellite can be suggested as the default.
    #[must_use]
    pub fn is_transmitting(self) -> bool {
        self == Self::Transmitting
    }
}

/// Polarization of a transmission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Polarization {
    /// Linear, horizontal.
    Horizontal,
    /// Linear, vertical.
    Vertical,
    /// Right-hand circular.
    RightHandCircular,
    /// Left-hand circular.
    LeftHandCircular,
}

/// Orbit of the satellite.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Orbit {
    /// Geostationary: a fixed longitude.
    Geostationary {
        /// Longitude in degrees, east positive, from -180 to 180.
        longitude_degrees: Verified<f64>,
    },
    /// Any other orbit: the position comes from orbital data (Phase 11), referenced here.
    Other {
        /// Identifier of the orbital data set of the satellite (for example a catalog number).
        orbital_data_reference: Verified<String>,
    },
}

/// One transmission of a satellite.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Transmission {
    /// Identifier, unique inside the profile.
    pub id: String,
    /// Identifier of the protocol plugin that decodes it.
    pub plugin: String,
    /// Centre frequency in hertz.
    pub frequency_hz: Verified<u64>,
    /// Polarization.
    pub polarization: Polarization,
    /// Name of the symbol rate in the protocol plugin, when the rate differs per satellite. The
    /// value is the plugin's, never copied here.
    #[serde(default)]
    pub symbol_rate_reference: Option<String>,
    /// Name of the transmission mode in the protocol plugin, for protocols whose modulation or
    /// coding differs per satellite (schema version 3). The mode's values are the plugin's, never
    /// copied here; a satellite that changes mode gets a new profile version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode_reference: Option<String>,
}

/// A satellite profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Profile {
    /// Version of the file format.
    pub schema_version: u64,
    /// Identifier, unique among profiles.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Operator or agency.
    pub operator: String,
    /// Version of the profile's content, from 1; raised whenever a verified value changes.
    pub profile_version: u32,
    /// The profile is an invented example for tests and documentation, not data about a real
    /// satellite.
    #[serde(default)]
    pub synthetic: bool,
    /// Orbit.
    pub orbit: Orbit,
    /// Operational status.
    pub status: Verified<OperationalStatus>,
    /// Transmissions, at least one.
    pub transmissions: Vec<Transmission>,
    /// NORAD catalog number, used to find the satellite's orbital elements (task 110). Added in
    /// schema version 2; absent when it is not verified.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub norad_id: Option<Verified<u32>>,
    /// Notes for pointing the antenna at this satellite. Added in schema version 2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pointing_notes: Option<String>,
}

impl Profile {
    /// The transmission with this identifier.
    #[must_use]
    pub fn transmission(&self, id: &str) -> Option<&Transmission> {
        self.transmissions.iter().find(|t| t.id == id)
    }
}

/// Parses and validates the text of a profile file.
///
/// # Errors
/// Every reason the profile is not accepted, in English, naming the field.
pub fn parse(text: &str) -> Result<Profile, Vec<String>> {
    if text.len() > MAX_PROFILE_BYTES {
        return Err(vec![format!(
            "the file is larger than {MAX_PROFILE_BYTES} bytes"
        )]);
    }
    let value: Value =
        serde_json::from_str(text).map_err(|e| vec![format!("not valid JSON: {e}")])?;
    let found = match value.get("schemaVersion").and_then(Value::as_u64) {
        Some(found) if (MIN_PROFILE_SCHEMA_VERSION..=PROFILE_SCHEMA_VERSION).contains(&found) => {
            found
        }
        Some(found) => {
            return Err(vec![format!(
                "`schemaVersion` {found} is not supported (this build reads \
                 {MIN_PROFILE_SCHEMA_VERSION} to {PROFILE_SCHEMA_VERSION})"
            )]);
        }
        None => return Err(vec!["`schemaVersion` is required".to_owned()]),
    };
    let mut profile: Profile = serde_json::from_value(value).map_err(|e| vec![e.to_string()])?;
    let mut reasons = validate(&profile);
    // Migration: a version 1 file has no pointing fields, a version 1 or 2 file no transmission
    // mode; both are read as version 3.
    if found < POINTING_SCHEMA_VERSION
        && (profile.norad_id.is_some() || profile.pointing_notes.is_some())
    {
        reasons.push(format!(
            "`noradId` and `pointingNotes` need `schemaVersion` {POINTING_SCHEMA_VERSION}"
        ));
    }
    if found < PROFILE_SCHEMA_VERSION
        && profile
            .transmissions
            .iter()
            .any(|t| t.mode_reference.is_some())
    {
        reasons.push(format!(
            "`transmissions[].modeReference` needs `schemaVersion` {PROFILE_SCHEMA_VERSION}"
        ));
    }
    profile.schema_version = PROFILE_SCHEMA_VERSION;
    if reasons.is_empty() {
        Ok(profile)
    } else {
        Err(reasons)
    }
}

fn text_problem(path: &str, text: &str, reasons: &mut Vec<String>) {
    if text.trim().is_empty() {
        reasons.push(format!("`{path}` is required"));
    } else if text.chars().count() > MAX_TEXT_CHARS {
        reasons.push(format!(
            "`{path}` is longer than {MAX_TEXT_CHARS} characters"
        ));
    }
}

fn identifier_problem(path: &str, text: &str, reasons: &mut Vec<String>) {
    if !is_identifier(text) {
        reasons.push(format!(
            "`{path}` must be lowercase letters, digits and hyphens (1 to 64 characters)"
        ));
    }
}

fn verified_problems<T>(path: &str, verified: &Verified<T>, reasons: &mut Vec<String>) {
    text_problem(&format!("{path}.source"), &verified.source, reasons);
    if verified.verified_on.is_empty() {
        reasons.push(format!("`{path}.verifiedOn` is required"));
    } else if !is_date(&verified.verified_on) {
        reasons.push(format!("`{path}.verifiedOn` must be a date, YYYY-MM-DD"));
    }
}

/// Whether `text` is a calendar date, `YYYY-MM-DD`.
fn is_date(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    let [year, month, day] = parts[..] else {
        return false;
    };
    if year.len() != 4 || month.len() != 2 || day.len() != 2 {
        return false;
    }
    let (Ok(year), Ok(month), Ok(day)) = (
        year.parse::<u32>(),
        month.parse::<u32>(),
        day.parse::<u32>(),
    ) else {
        return false;
    };
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    year >= 1957 && (1..=days).contains(&day)
}

/// The reasons a parsed profile is not acceptable (empty when it is).
#[must_use]
pub fn validate(profile: &Profile) -> Vec<String> {
    let mut reasons = Vec::new();
    identifier_problem("id", &profile.id, &mut reasons);
    text_problem("name", &profile.name, &mut reasons);
    text_problem("operator", &profile.operator, &mut reasons);
    if profile.profile_version == 0 {
        reasons.push("`profileVersion` starts at 1".to_owned());
    }
    match &profile.orbit {
        Orbit::Geostationary { longitude_degrees } => {
            verified_problems("orbit.longitudeDegrees", longitude_degrees, &mut reasons);
            let longitude = longitude_degrees.value;
            if !(-180.0..=180.0).contains(&longitude) {
                reasons.push("`orbit.longitudeDegrees.value` must be from -180 to 180".to_owned());
            }
        }
        Orbit::Other {
            orbital_data_reference,
        } => {
            verified_problems(
                "orbit.orbitalDataReference",
                orbital_data_reference,
                &mut reasons,
            );
            text_problem(
                "orbit.orbitalDataReference.value",
                &orbital_data_reference.value,
                &mut reasons,
            );
        }
    }
    verified_problems("status", &profile.status, &mut reasons);
    if let Some(norad) = &profile.norad_id {
        verified_problems("noradId", norad, &mut reasons);
        if !(1..=MAX_NORAD_ID).contains(&norad.value) {
            reasons.push(format!("`noradId.value` must be from 1 to {MAX_NORAD_ID}"));
        }
    }
    if let Some(notes) = &profile.pointing_notes
        && notes.chars().count() > MAX_POINTING_NOTES_CHARS
    {
        reasons.push(format!(
            "`pointingNotes` is longer than {MAX_POINTING_NOTES_CHARS} characters"
        ));
    }
    if profile.transmissions.is_empty() {
        reasons.push("`transmissions` needs at least one entry".to_owned());
    }
    if profile.transmissions.len() > MAX_TRANSMISSIONS {
        reasons.push(format!(
            "`transmissions` has more than {MAX_TRANSMISSIONS} entries"
        ));
    }
    for (index, transmission) in profile.transmissions.iter().enumerate() {
        let at = format!("transmissions[{index}]");
        identifier_problem(&format!("{at}.id"), &transmission.id, &mut reasons);
        if profile.transmissions[..index]
            .iter()
            .any(|other| other.id == transmission.id)
        {
            reasons.push(format!("`{at}.id` repeats an earlier transmission"));
        }
        identifier_problem(&format!("{at}.plugin"), &transmission.plugin, &mut reasons);
        if let Some(reference) = &transmission.symbol_rate_reference {
            identifier_problem(
                &format!("{at}.symbolRateReference"),
                reference,
                &mut reasons,
            );
        }
        if let Some(reference) = &transmission.mode_reference {
            identifier_problem(&format!("{at}.modeReference"), reference, &mut reasons);
        }
        verified_problems(
            &format!("{at}.frequencyHz"),
            &transmission.frequency_hz,
            &mut reasons,
        );
        if !(MIN_FREQUENCY_HZ..=MAX_FREQUENCY_HZ).contains(&transmission.frequency_hz.value) {
            reasons.push(format!(
                "`{at}.frequencyHz.value` must be from {MIN_FREQUENCY_HZ} to {MAX_FREQUENCY_HZ} Hz"
            ));
        }
    }
    reasons
}

/// The synthetic example used by tests; it describes no real satellite and is not part of the
/// built-in list.
#[cfg(test)]
pub(crate) const EXAMPLE: &str = include_str!("../tests/data/synthetic-example.json");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_synthetic_example_is_valid_and_marked() {
        let profile = parse(EXAMPLE).unwrap();
        assert!(profile.synthetic);
        assert_eq!(profile.id, "example-geo-1");
        assert_eq!(profile.transmissions.len(), 2);
        assert!(profile.status.value.is_transmitting());
        assert!(profile.transmission("main").is_some());
        assert!(profile.transmission("nope").is_none());
    }

    fn with(change: impl FnOnce(&mut Value)) -> Result<Profile, Vec<String>> {
        let mut value: Value = serde_json::from_str(EXAMPLE).unwrap();
        change(&mut value);
        parse(&value.to_string())
    }

    fn reasons(change: impl FnOnce(&mut Value)) -> String {
        with(change).unwrap_err().join(" | ")
    }

    #[test]
    fn a_missing_source_is_refused_naming_the_field() {
        let found = reasons(|v| {
            v["transmissions"][0]["frequencyHz"]
                .as_object_mut()
                .unwrap()
                .remove("source");
        });
        assert!(
            found.contains("`transmissions[0].frequencyHz.source` is required"),
            "{found}"
        );
        let found = reasons(|v| {
            v["status"].as_object_mut().unwrap().remove("verifiedOn");
        });
        assert!(found.contains("`status.verifiedOn` is required"), "{found}");
        let found = reasons(|v| {
            v["orbit"]["longitudeDegrees"]["source"] = Value::from("   ");
        });
        assert!(
            found.contains("`orbit.longitudeDegrees.source` is required"),
            "{found}"
        );
    }

    #[test]
    fn a_wrong_or_missing_schema_version_is_refused() {
        assert!(reasons(|v| v["schemaVersion"] = Value::from(4)).contains("not supported"));
        assert!(reasons(|v| v["schemaVersion"] = Value::from(0)).contains("not supported"));
        assert!(
            reasons(|v| {
                v.as_object_mut().unwrap().remove("schemaVersion");
            })
            .contains("`schemaVersion` is required")
        );
        assert!(parse("not json").unwrap_err()[0].starts_with("not valid JSON"));
        assert!(parse(&" ".repeat(MAX_PROFILE_BYTES + 1)).is_err());
    }

    #[test]
    fn unknown_fields_and_wrong_types_are_refused() {
        assert!(with(|v| v["extra"] = Value::from(1)).is_err());
        assert!(with(|v| v["transmissions"][0]["polarization"] = Value::from("diagonal")).is_err());
        assert!(with(|v| v["status"]["value"] = Value::from("maybe")).is_err());
        assert!(with(|v| v["orbit"]["type"] = Value::from("lunar")).is_err());
    }

    #[test]
    fn values_are_range_and_format_checked() {
        assert!(reasons(|v| v["id"] = Value::from("Bad Id")).contains("`id`"));
        assert!(reasons(|v| v["name"] = Value::from("")).contains("`name` is required"));
        assert!(reasons(|v| v["profileVersion"] = Value::from(0)).contains("`profileVersion`"));
        assert!(
            reasons(|v| v["orbit"]["longitudeDegrees"]["value"] = Value::from(181.0))
                .contains("-180 to 180")
        );
        assert!(
            reasons(|v| v["transmissions"][0]["frequencyHz"]["value"] = Value::from(5))
                .contains("`transmissions[0].frequencyHz.value`")
        );
        assert!(
            reasons(|v| v["status"]["verifiedOn"] = Value::from("2026-02-30"))
                .contains("must be a date")
        );
        assert!(
            reasons(|v| v["transmissions"][1]["id"] = Value::from("main"))
                .contains("repeats an earlier transmission")
        );
        assert!(
            reasons(|v| v["transmissions"] = Value::Array(Vec::new()))
                .contains("at least one entry")
        );
        assert!(
            reasons(|v| v["transmissions"][0]["plugin"] = Value::from("Not A Plugin"))
                .contains("`transmissions[0].plugin`")
        );
    }

    #[test]
    fn other_orbits_reference_orbital_data() {
        let profile = with(|v| {
            v["orbit"] = serde_json::json!({
                "type": "other",
                "orbitalDataReference": {
                    "value": "catalog-12345",
                    "source": "Synthetic test source",
                    "verifiedOn": "2026-01-15"
                }
            });
        })
        .unwrap();
        assert!(matches!(profile.orbit, Orbit::Other { .. }));
        let found = reasons(|v| {
            v["orbit"] = serde_json::json!({
                "type": "other",
                "orbitalDataReference": { "value": "", "source": "s", "verifiedOn": "2026-01-15" }
            });
        });
        assert!(found.contains("orbitalDataReference.value"), "{found}");
    }

    #[test]
    fn a_version_one_profile_is_migrated_without_pointing_fields() {
        let profile = with(|v| v["schemaVersion"] = Value::from(1)).unwrap();
        assert_eq!(profile.schema_version, PROFILE_SCHEMA_VERSION);
        assert!(profile.norad_id.is_none());
        assert!(profile.pointing_notes.is_none());
        // A version 1 file cannot carry the version 2 fields.
        let found = reasons(|v| {
            v["schemaVersion"] = Value::from(1);
            v["pointingNotes"] = Value::from("x");
        });
        assert!(found.contains("need `schemaVersion` 2"), "{found}");
    }

    #[test]
    fn the_transmission_mode_needs_version_three_and_an_identifier() {
        let profile = with(|v| {
            v["schemaVersion"] = Value::from(3);
            v["transmissions"][0]["modeReference"] = Value::from("mode-a");
        })
        .unwrap();
        assert_eq!(
            profile.transmissions[0].mode_reference.as_deref(),
            Some("mode-a")
        );
        assert_eq!(profile.transmissions[1].mode_reference, None);
        let value = serde_json::to_value(&profile).unwrap();
        assert_eq!(value["transmissions"][0]["modeReference"], "mode-a");
        assert!(value["transmissions"][1].get("modeReference").is_none());
        assert_eq!(parse(&value.to_string()).unwrap(), profile);
        let found = reasons(|v| {
            v["schemaVersion"] = Value::from(2);
            v["transmissions"][0]["modeReference"] = Value::from("mode-a");
        });
        assert!(found.contains("needs `schemaVersion` 3"), "{found}");
        let found = reasons(|v| {
            v["schemaVersion"] = Value::from(3);
            v["transmissions"][0]["modeReference"] = Value::from("Mode A");
        });
        assert!(
            found.contains("`transmissions[0].modeReference`"),
            "{found}"
        );
        // A version 2 profile without a mode is read as version 3.
        let profile = with(|v| v["schemaVersion"] = Value::from(2)).unwrap();
        assert_eq!(profile.schema_version, PROFILE_SCHEMA_VERSION);
    }

    #[test]
    fn pointing_fields_are_verified_and_range_checked() {
        let profile = with(|v| {
            v["schemaVersion"] = Value::from(2);
            v["noradId"] = serde_json::json!({
                "value": 12345, "source": "Synthetic test source", "verifiedOn": "2026-01-15"
            });
            v["pointingNotes"] = Value::from("Clear view of the horizon needed");
        })
        .unwrap();
        assert_eq!(profile.norad_id.as_ref().unwrap().value, 12345);
        let value = serde_json::to_value(&profile).unwrap();
        assert_eq!(value["noradId"]["value"], 12345);
        assert_eq!(parse(&value.to_string()).unwrap(), profile);
        let found = reasons(|v| {
            v["noradId"] = serde_json::json!({
                "value": 0, "source": "", "verifiedOn": "2026-01-15"
            });
        });
        assert!(found.contains("`noradId.source` is required"), "{found}");
        assert!(found.contains("`noradId.value` must be from 1"), "{found}");
        let found = reasons(|v| v["pointingNotes"] = Value::from("x".repeat(501)));
        assert!(found.contains("`pointingNotes` is longer"), "{found}");
    }

    #[test]
    fn dates_are_real_calendar_dates() {
        assert!(is_date("2024-02-29"));
        assert!(!is_date("2023-02-29"));
        assert!(!is_date("2026-13-01"));
        assert!(!is_date("2026-1-01"));
        assert!(!is_date("26-01-01"));
        assert!(!is_date("2026-01-00"));
        assert!(!is_date("1900-02-29"));
        assert!(is_date("2000-02-29"));
    }

    #[test]
    fn the_profile_serializes_with_camel_case_keys() {
        let profile = parse(EXAMPLE).unwrap();
        let value = serde_json::to_value(&profile).unwrap();
        assert_eq!(value["profileVersion"], 3);
        assert_eq!(value["orbit"]["type"], "geostationary");
        assert_eq!(
            value["transmissions"][0]["frequencyHz"]["verifiedOn"],
            "2026-01-15"
        );
        assert_eq!(value["status"]["value"], "transmitting");
        assert_eq!(parse(&value.to_string()).unwrap(), profile);
    }
}
