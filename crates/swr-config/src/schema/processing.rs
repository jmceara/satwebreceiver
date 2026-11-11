// SPDX-License-Identifier: GPL-3.0-or-later

//! `processing` section: overrides of individual values of the performance profile (task 153).
//! The profile itself is selected from the detected platform (`swr_core::PerformanceProfile`).

use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use swr_core::{ParameterKind, ProfileOverrides};

/// `processing` section.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Processing {
    /// Overrides of profile values, each inside its hard limits. Written as an object
    /// `{ "<parameter key>": <number or flag> }`; empty by default (the profile values apply).
    #[serde(serialize_with = "serialize_overrides")]
    pub profile_overrides: ProfileOverrides,
}

fn serialize_overrides<S: Serializer>(
    overrides: &ProfileOverrides,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let mut map = serializer.serialize_map(Some(overrides.len()))?;
    for (parameter, value) in overrides.iter() {
        match parameter.kind() {
            ParameterKind::Flag => map.serialize_entry(parameter.key(), &(value != 0))?,
            ParameterKind::Number => map.serialize_entry(parameter.key(), &value)?,
        }
    }
    map.end()
}

#[cfg(test)]
mod tests {
    use super::*;
    use swr_core::Parameter;

    #[test]
    fn overrides_are_written_as_an_object_with_flags_as_booleans() {
        let mut processing = Processing::default();
        assert_eq!(
            serde_json::to_value(&processing).unwrap(),
            serde_json::json!({ "profileOverrides": {} })
        );
        processing
            .profile_overrides
            .set(Parameter::FftMaxSize, 2048)
            .unwrap();
        processing
            .profile_overrides
            .set(Parameter::MergePipelineSegments, 1)
            .unwrap();
        assert_eq!(
            serde_json::to_value(&processing).unwrap(),
            serde_json::json!({
                "profileOverrides": { "mergePipelineSegments": true, "fftMaxSize": 2048 }
            })
        );
    }
}
