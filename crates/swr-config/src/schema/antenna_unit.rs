// SPDX-License-Identifier: GPL-3.0-or-later

//! `antenna.antenna` (task 108): the antenna record. Every key is optional and nothing is
//! invented: the default is an empty object. The record describes the equipment; it carries no
//! location, so it is not personal data.

use serde::Serialize;
use serde_json::Value;

use super::sdr::Real;

/// Antenna types.
pub const ANTENNA_TYPES: [&str; 4] = ["dish", "grid", "patchHelix", "other"];
/// Polarizations: `linear` (GOES), `rhcp` and `lhcp` (right and left hand circular), `dual`.
pub const POLARIZATIONS: [&str; 4] = ["linear", "rhcp", "lhcp", "dual"];
/// Mount types.
pub const MOUNTS: [&str; 3] = ["fixed", "polar", "azEl"];
/// Kinds of front-end element.
pub const FRONT_END_KINDS: [&str; 4] = ["lna", "filter", "cable", "other"];
/// Most front-end elements in the chain.
pub const MAX_FRONT_END_ITEMS: usize = 12;
/// Longest feed or front-end description, in characters.
pub const MAX_ANTENNA_TEXT_CHARS: usize = 64;
/// Longest notes, in characters.
pub const MAX_ANTENNA_NOTES_CHARS: usize = 500;
/// Smallest accepted dimension, in meters.
pub const MIN_ANTENNA_DIMENSION_M: f64 = 0.01;
/// Largest accepted dimension, in meters.
pub const MAX_ANTENNA_DIMENSION_M: f64 = 30.0;

/// One element of the front-end chain, in signal order from the antenna.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FrontEndItem {
    /// One of [`FRONT_END_KINDS`].
    pub kind: String,
    /// Free description (model, length, ...).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// `antenna.antenna`: the antenna record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AntennaUnit {
    /// One of [`ANTENNA_TYPES`].
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Dish diameter in meters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diameter_m: Option<Real>,
    /// Width in meters (grid and other shapes).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width_m: Option<Real>,
    /// Height in meters (grid and other shapes).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height_m: Option<Real>,
    /// Feed description.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feed: Option<String>,
    /// One of [`POLARIZATIONS`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub polarization: Option<String>,
    /// One of [`MOUNTS`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mount: Option<String>,
    /// The front-end chain.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub front_end: Vec<FrontEndItem>,
    /// Notes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

/// The `antenna` object of a document that passed the field rules; `None` when a value cannot be
/// read (the caller treats it as an error).
pub(crate) fn antenna_unit_from_value(value: &Value) -> Option<AntennaUnit> {
    let object = value.as_object()?;
    let text = |key: &str| -> Option<Option<String>> {
        match object.get(key) {
            None => Some(None),
            Some(v) => Some(Some(v.as_str()?.to_owned())),
        }
    };
    let real = |key: &str| -> Option<Option<Real>> {
        match object.get(key) {
            None => Some(None),
            Some(v) => Some(Some(Real(v.as_f64()?))),
        }
    };
    let front_end = match object.get("frontEnd") {
        None => Vec::new(),
        Some(list) => list
            .as_array()?
            .iter()
            .map(|item| {
                let item = item.as_object()?;
                Some(FrontEndItem {
                    kind: item.get("kind")?.as_str()?.to_owned(),
                    description: match item.get("description") {
                        None => None,
                        Some(v) => Some(v.as_str()?.to_owned()),
                    },
                })
            })
            .collect::<Option<Vec<_>>>()?,
    };
    Some(AntennaUnit {
        kind: text("type")?,
        diameter_m: real("diameterM")?,
        width_m: real("widthM")?,
        height_m: real("heightM")?,
        feed: text("feed")?,
        polarization: text("polarization")?,
        mount: text("mount")?,
        front_end,
        notes: text("notes")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_is_read_and_written_with_its_keys() {
        let value = serde_json::json!({
            "type": "dish", "diameterM": 1.2, "feed": "linear feed", "polarization": "linear",
            "mount": "azEl", "notes": "n",
            "frontEnd": [{ "kind": "lna", "description": "x" }, { "kind": "cable" }]
        });
        let unit = antenna_unit_from_value(&value).unwrap();
        assert_eq!(serde_json::to_value(&unit).unwrap(), value);
        assert_eq!(unit.front_end.len(), 2);
    }

    #[test]
    fn the_default_is_empty_and_a_wrong_type_is_unreadable() {
        let empty = antenna_unit_from_value(&serde_json::json!({})).unwrap();
        assert_eq!(empty, AntennaUnit::default());
        assert_eq!(serde_json::to_value(&empty).unwrap(), serde_json::json!({}));
        assert!(antenna_unit_from_value(&serde_json::json!({ "diameterM": "1" })).is_none());
        assert!(antenna_unit_from_value(&serde_json::json!({ "frontEnd": [{}] })).is_none());
    }
}
