// SPDX-License-Identifier: GPL-3.0-or-later

//! `GET /api/v1/system/platform`: the platform description, the selected performance profile
//! with every parameter and the active overrides, and the degradation contract (task 153).
//!
//! The body is built from the platform detected once at startup; the handler reads nothing from
//! the operating system.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use serde_json::Value;
use swr_core::{
    DegradationLevel, DegradationThresholds, HYSTERESIS_PERCENT, Parameter, ParameterKind,
    PerformanceProfile, Platform, Priority,
};

use crate::response::json_response;
use crate::system::ApiContext;

/// Body of `GET /api/v1/system/platform`. Values that cannot be determined are `null`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformBody {
    description: DescriptionBody,
    profile: ProfileBody,
    degradation: DegradationBody,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DescriptionBody {
    os: OsBody,
    architecture: &'static str,
    hardware_model: Option<String>,
    board: &'static str,
    logical_cores: Option<usize>,
    physical_cores: Option<usize>,
    total_memory_bytes: Option<u64>,
    simd: Vec<&'static str>,
    data_storage_class: &'static str,
}

#[derive(Debug, Serialize)]
struct OsBody {
    family: &'static str,
    name: Option<String>,
    version: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProfileBody {
    id: &'static str,
    name: &'static str,
    selection_reason: &'static str,
    fallback: bool,
    parameters: Vec<ParameterBody>,
    overrides: Vec<OverrideBody>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ParameterBody {
    key: &'static str,
    kind: &'static str,
    unit: &'static str,
    value: Value,
    profile_value: Value,
    minimum: Option<u32>,
    maximum: Option<u32>,
    power_of_two: bool,
    overridden: bool,
    estimate: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct OverrideBody {
    key: &'static str,
    value: Value,
    profile_value: Value,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DegradationBody {
    priorities: Vec<&'static str>,
    hysteresis_percent: u8,
    levels: Vec<LevelBody>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LevelBody {
    level: &'static str,
    from_load_percent: u8,
    treatments: Vec<TreatmentBody>,
}

#[derive(Debug, Serialize)]
struct TreatmentBody {
    priority: &'static str,
    treatment: &'static str,
}

/// A value as written in the configuration: flags as `true`/`false`, numbers as numbers.
fn json_value(parameter: Parameter, value: u32) -> Value {
    match parameter.kind() {
        ParameterKind::Flag => Value::Bool(value != 0),
        ParameterKind::Number => Value::from(value),
    }
}

fn parameters(profile: &PerformanceProfile) -> Vec<ParameterBody> {
    Parameter::ALL
        .iter()
        .map(|&parameter| {
            let number = parameter.kind() == ParameterKind::Number;
            ParameterBody {
                key: parameter.key(),
                kind: if number { "number" } else { "flag" },
                unit: parameter.unit(),
                value: json_value(parameter, profile.value(parameter)),
                profile_value: json_value(parameter, profile.profile_value(parameter)),
                minimum: number.then(|| parameter.minimum()),
                maximum: number.then(|| parameter.maximum()),
                power_of_two: parameter.power_of_two(),
                overridden: profile.is_overridden(parameter),
                estimate: profile.is_estimate(parameter),
            }
        })
        .collect()
}

fn degradation(profile: &PerformanceProfile) -> DegradationBody {
    let thresholds = DegradationThresholds::from_profile(profile);
    let from = |level| match level {
        DegradationLevel::Normal => 0,
        DegradationLevel::Elevated => thresholds.elevated,
        DegradationLevel::High => thresholds.high,
        DegradationLevel::Critical => thresholds.critical,
    };
    DegradationBody {
        priorities: Priority::ALL.iter().map(|p| p.name()).collect(),
        hysteresis_percent: HYSTERESIS_PERCENT,
        levels: DegradationLevel::ALL
            .iter()
            .map(|&level| LevelBody {
                level: level.name(),
                from_load_percent: from(level),
                treatments: Priority::ALL
                    .iter()
                    .map(|&priority| TreatmentBody {
                        priority: priority.name(),
                        treatment: level.treatment(priority).name(),
                    })
                    .collect(),
            })
            .collect(),
    }
}

impl PlatformBody {
    /// The body for a platform.
    #[must_use]
    pub fn new(platform: &Platform) -> Self {
        let description = platform.description();
        let info = description.info();
        let profile = platform.profile();
        Self {
            description: DescriptionBody {
                os: OsBody {
                    family: description.family().name(),
                    name: info.os_name().map(str::to_owned),
                    version: info.os_version().map(str::to_owned),
                },
                architecture: info.architecture(),
                hardware_model: info.hardware_model().map(str::to_owned),
                board: description.board().name(),
                logical_cores: description.logical_cores(),
                physical_cores: description.physical_cores(),
                total_memory_bytes: description.total_memory_bytes(),
                simd: description.simd().names(),
                data_storage_class: description.storage().name(),
            },
            profile: ProfileBody {
                id: profile.id().name(),
                name: profile.id().display_name(),
                selection_reason: profile.reason().name(),
                fallback: profile.is_fallback(),
                parameters: parameters(profile),
                overrides: profile
                    .overrides()
                    .iter()
                    .map(|(parameter, value)| OverrideBody {
                        key: parameter.key(),
                        value: json_value(parameter, value),
                        profile_value: json_value(parameter, profile.profile_value(parameter)),
                    })
                    .collect(),
            },
            degradation: degradation(profile),
        }
    }
}

/// `GET /api/v1/system/platform`: public while authentication does not exist, like
/// `GET /api/v1/system/info`.
pub(crate) async fn system_platform(State(context): State<ApiContext>) -> Response {
    json_response(StatusCode::OK, &PlatformBody::new(context.platform()))
}
