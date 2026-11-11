// SPDX-License-Identifier: GPL-3.0-or-later

//! The general information source: system state, uptime, operating system, hardware model,
//! architecture and software version.

use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::source::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Reading, SourceFailure, Value,
};

/// Name of the system state measurement.
pub const GENERAL_STATE: &str = "general.state";
/// Name of the uptime measurement.
pub const GENERAL_UPTIME: &str = "general.uptime";
/// Name of the operating system measurement.
pub const GENERAL_OS: &str = "general.os";
/// Name of the hardware model measurement.
pub const GENERAL_HARDWARE_MODEL: &str = "general.hardware_model";
/// Name of the architecture measurement.
pub const GENERAL_ARCHITECTURE: &str = "general.architecture";
/// Name of the software version measurement.
pub const GENERAL_VERSION: &str = "general.version";

/// The facts detected once at startup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneralFacts {
    /// Operating system name.
    pub os_name: Option<String>,
    /// Operating system version.
    pub os_version: Option<String>,
    /// Hardware model as the platform reports it.
    pub hardware_model: Option<String>,
    /// Architecture of the binary.
    pub architecture: &'static str,
    /// Software version, `MAJOR.MINOR.PATCH`.
    pub version: &'static str,
}

/// Reads the current system state name; injected by the composition root.
pub type StateReader = Arc<dyn Fn() -> String + Send + Sync>;
/// Reads the time elapsed since the application started; injected by the composition root.
pub type UptimeReader = Arc<dyn Fn() -> Duration + Send + Sync>;

/// The general information source.
pub struct GeneralSource {
    facts: GeneralFacts,
    state: StateReader,
    uptime: UptimeReader,
}

impl GeneralSource {
    /// A source with the facts, the state reader and the uptime reader.
    #[must_use]
    pub fn new(facts: GeneralFacts, state: StateReader, uptime: UptimeReader) -> Self {
        Self {
            facts,
            state,
            uptime,
        }
    }

    /// An uptime reader that counts from now, monotonic.
    #[must_use]
    pub fn uptime_since_now() -> UptimeReader {
        let started = Instant::now();
        Arc::new(move || started.elapsed())
    }
}

fn optional(name: &'static str, value: Option<String>) -> Reading {
    value.map_or_else(
        || Reading::unavailable(name),
        |value| Reading::measured(name, Value::Text(value)),
    )
}

impl MeasurementSource for GeneralSource {
    fn id(&self) -> &'static str {
        "general"
    }

    fn group(&self) -> IntervalGroup {
        IntervalGroup::Slow
    }

    fn specs(&self) -> Vec<MeasurementSpec> {
        let text = |name| MeasurementSpec {
            name,
            unit: "text",
            history: false,
        };
        vec![
            text(GENERAL_STATE),
            MeasurementSpec {
                name: GENERAL_UPTIME,
                unit: "s",
                history: false,
            },
            text(GENERAL_OS),
            text(GENERAL_HARDWARE_MODEL),
            text(GENERAL_ARCHITECTURE),
            text(GENERAL_VERSION),
        ]
    }

    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        // Name and version when both are known, the name alone otherwise; never a made-up value.
        let os = match (&self.facts.os_name, &self.facts.os_version) {
            (Some(name), Some(version)) => Some(format!("{name} {version}")),
            (Some(name), None) => Some(name.clone()),
            _ => None,
        };
        Ok(vec![
            Reading::measured(GENERAL_STATE, Value::Text((self.state)())),
            Reading::measured(GENERAL_UPTIME, Value::Integer((self.uptime)().as_secs())),
            optional(GENERAL_OS, os),
            optional(GENERAL_HARDWARE_MODEL, self.facts.hardware_model.clone()),
            Reading::measured(
                GENERAL_ARCHITECTURE,
                Value::Text(self.facts.architecture.to_owned()),
            ),
            Reading::measured(GENERAL_VERSION, Value::Text(self.facts.version.to_owned())),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::Provenance;

    fn facts(os_version: Option<&str>, model: Option<&str>) -> GeneralFacts {
        GeneralFacts {
            os_name: Some("Debian GNU/Linux".to_owned()),
            os_version: os_version.map(str::to_owned),
            hardware_model: model.map(str::to_owned),
            architecture: "aarch64",
            version: "0.1.0",
        }
    }

    fn source(facts: GeneralFacts) -> GeneralSource {
        GeneralSource::new(
            facts,
            Arc::new(|| "Running".to_owned()),
            Arc::new(|| Duration::from_secs(90)),
        )
    }

    fn find<'a>(readings: &'a [Reading], name: &str) -> &'a Reading {
        readings.iter().find(|r| r.name == name).unwrap()
    }

    #[test]
    fn reports_the_real_values() {
        let readings = source(facts(Some("12"), Some("Raspberry Pi 4 Model B")))
            .sample()
            .unwrap();
        assert_eq!(
            find(&readings, GENERAL_UPTIME).value,
            Some(Value::Integer(90))
        );
        assert_eq!(
            find(&readings, GENERAL_OS).value,
            Some(Value::Text("Debian GNU/Linux 12".to_owned()))
        );
        assert_eq!(
            find(&readings, GENERAL_STATE).value,
            Some(Value::Text("Running".to_owned()))
        );
        assert!(
            readings
                .iter()
                .all(|r| r.provenance == Provenance::Measured)
        );
    }

    #[test]
    fn absent_facts_are_unavailable_not_invented() {
        let readings = source(facts(None, None)).sample().unwrap();
        assert_eq!(
            find(&readings, GENERAL_OS).value,
            Some(Value::Text("Debian GNU/Linux".to_owned()))
        );
        let model = find(&readings, GENERAL_HARDWARE_MODEL);
        assert_eq!(model.value, None);
        assert_eq!(model.provenance, Provenance::Unavailable);
    }

    #[test]
    fn every_reading_is_declared() {
        let mut general = source(facts(Some("12"), None));
        let specs = general.specs();
        for reading in general.sample().unwrap() {
            assert!(specs.iter().any(|s| s.name == reading.name));
        }
    }
}
