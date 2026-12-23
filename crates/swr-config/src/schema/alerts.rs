// SPDX-License-Identifier: GPL-3.0-or-later

//! `alerts` section (task 311, ADR-039): the alert rules and the noise settings. Plain data: the
//! catalogue below says which conditions and thresholds each source accepts, so that a rule is
//! checked when the document is; what a source is read from is in `docs/modules/swr-alert.md`.

use std::collections::BTreeMap;

use serde::{Serialize, Serializer};
use serde_json::{Map, Value};

use super::sdr::Real;

/// Most entries of `alerts.rules`.
pub const MAX_ALERT_RULES: usize = 64;
/// Longest time a condition must hold before its rule fires, in seconds (one day).
pub const MAX_ALERT_FOR_SECONDS: u32 = 86_400;
/// Longest interval between repeats of an alert that stays active, in minutes (one week).
pub const MAX_ALERT_REPEAT_MINUTES: u32 = 10_080;
/// Default interval between repeats, in minutes.
pub const DEFAULT_ALERT_REPEAT_MINUTES: u32 = 60;
/// Longest grouping window, in seconds.
pub const MAX_ALERT_GROUPING_SECONDS: u32 = 3_600;
/// Default grouping window, in seconds.
pub const DEFAULT_ALERT_GROUPING_SECONDS: u32 = 30;
/// Most quiet periods.
pub const MAX_ALERT_QUIET_PERIODS: usize = 8;
/// Names of the days of a quiet period, Monday first.
pub const ALERT_DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// The keys of a rule.
pub(crate) const ALERT_RULE_KEYS: [&str; 6] = [
    "source",
    "condition",
    "threshold",
    "forSeconds",
    "severity",
    "enabled",
];

/// How a rule reads its source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AlertCondition {
    /// The state the source names is in effect; it clears when the state ends.
    Active,
    /// The event the source names happened. It has no duration and does not clear by itself.
    Occurs,
    /// The value is greater than the threshold.
    Above,
    /// The value is less than the threshold.
    Below,
    /// Nothing arrived for the number of minutes of the threshold.
    Absent,
}

impl AlertCondition {
    /// Every condition.
    pub const ALL: [Self; 5] = [
        Self::Active,
        Self::Occurs,
        Self::Above,
        Self::Below,
        Self::Absent,
    ];

    /// The stable name, as written in the file.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Occurs => "occurs",
            Self::Above => "above",
            Self::Below => "below",
            Self::Absent => "absent",
        }
    }

    /// The condition with this name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.name() == name)
    }

    /// Whether a rule with this condition has a threshold (required then, refused otherwise).
    #[must_use]
    pub const fn has_threshold(self) -> bool {
        matches!(self, Self::Above | Self::Below | Self::Absent)
    }

    /// Whether the condition can be required to hold for a time before the rule fires.
    #[must_use]
    pub const fn has_duration(self) -> bool {
        matches!(self, Self::Active | Self::Above | Self::Below)
    }
}

impl Serialize for AlertCondition {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

/// How much an alert matters, least first.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AlertSeverity {
    /// Worth knowing.
    Information,
    /// Needs attention.
    #[default]
    Warning,
    /// Reception or data is at risk now.
    Critical,
}

impl AlertSeverity {
    /// Every severity, least first.
    pub const ALL: [Self; 3] = [Self::Information, Self::Warning, Self::Critical];
    /// The stable names, in the order of [`Self::ALL`].
    pub const NAMES: [&'static str; 3] = ["information", "warning", "critical"];

    /// The stable name, as written in the file.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Information => "information",
            Self::Warning => "warning",
            Self::Critical => "critical",
        }
    }

    /// The severity with this name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }
}

impl Serialize for AlertSeverity {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

/// What a source accepts in a rule.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AlertSourceSpec {
    /// The conditions a rule on the source may have.
    pub conditions: &'static [AlertCondition],
    /// Unit of the threshold; `None` for a source without one.
    pub unit: Option<&'static str>,
    /// Smallest accepted threshold.
    pub minimum: f64,
    /// Largest accepted threshold.
    pub maximum: f64,
}

/// What a rule watches. The names are a stable contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AlertSource {
    /// A receiver in use was lost.
    DeviceDisconnected,
    /// A module is in `Warning` or `Error`.
    ModuleWarning,
    /// A module is in `Error`.
    ModuleError,
    /// A pipeline is in `Warning` or `Error`.
    PipelineWarning,
    /// A pipeline is in `Error`.
    PipelineError,
    /// A running pipeline lost the lock.
    PipelineLockLost,
    /// Samples lost in the last minute.
    ReceptionSampleLoss,
    /// Buffer overruns in the last minute.
    ReceptionBufferOverruns,
    /// Modulation error ratio of the received signal.
    SignalMer,
    /// Estimated channel error rate.
    SignalChannelErrorRate,
    /// Products received.
    ProductsReceived,
    /// A volume is over its warning or error threshold.
    StorageLowSpace,
    /// A volume is over its error threshold.
    StorageCriticalSpace,
    /// Used share of a volume.
    StorageUsed,
    /// The retention removed products.
    StorageRetentionExecuted,
    /// Processor temperature.
    SystemTemperature,
    /// Processor use.
    SystemCpu,
    /// Memory in use.
    SystemMemory,
    /// Failed sign-ins in the last minute.
    SecuritySignInFailed,
    /// Sign-in was blocked after repeated failures.
    SecurityLockout,
    /// The configuration changed.
    ConfigurationChanged,
    /// A backup could not be made.
    BackupFailed,
}

const STATE: AlertSourceSpec = AlertSourceSpec {
    conditions: &[AlertCondition::Active],
    unit: None,
    minimum: 0.0,
    maximum: 0.0,
};

const EVENT: AlertSourceSpec = AlertSourceSpec {
    conditions: &[AlertCondition::Occurs],
    ..STATE
};

const fn above(unit: &'static str, minimum: f64, maximum: f64) -> AlertSourceSpec {
    AlertSourceSpec {
        conditions: &[AlertCondition::Above],
        unit: Some(unit),
        minimum,
        maximum,
    }
}

impl AlertSource {
    /// Every source, in documentation order.
    pub const ALL: [Self; 22] = [
        Self::DeviceDisconnected,
        Self::ModuleWarning,
        Self::ModuleError,
        Self::PipelineWarning,
        Self::PipelineError,
        Self::PipelineLockLost,
        Self::ReceptionSampleLoss,
        Self::ReceptionBufferOverruns,
        Self::SignalMer,
        Self::SignalChannelErrorRate,
        Self::ProductsReceived,
        Self::StorageLowSpace,
        Self::StorageCriticalSpace,
        Self::StorageUsed,
        Self::StorageRetentionExecuted,
        Self::SystemTemperature,
        Self::SystemCpu,
        Self::SystemMemory,
        Self::SecuritySignInFailed,
        Self::SecurityLockout,
        Self::ConfigurationChanged,
        Self::BackupFailed,
    ];

    /// The stable name, as written in the file.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::DeviceDisconnected => "device.disconnected",
            Self::ModuleWarning => "module.warning",
            Self::ModuleError => "module.error",
            Self::PipelineWarning => "pipeline.warning",
            Self::PipelineError => "pipeline.error",
            Self::PipelineLockLost => "pipeline.lock_lost",
            Self::ReceptionSampleLoss => "reception.sample_loss",
            Self::ReceptionBufferOverruns => "reception.buffer_overruns",
            Self::SignalMer => "signal.mer",
            Self::SignalChannelErrorRate => "signal.channel_error_rate",
            Self::ProductsReceived => "products.received",
            Self::StorageLowSpace => "storage.low_space",
            Self::StorageCriticalSpace => "storage.critical_space",
            Self::StorageUsed => "storage.used",
            Self::StorageRetentionExecuted => "storage.retention_executed",
            Self::SystemTemperature => "system.temperature",
            Self::SystemCpu => "system.cpu",
            Self::SystemMemory => "system.memory",
            Self::SecuritySignInFailed => "security.sign_in_failed",
            Self::SecurityLockout => "security.lockout",
            Self::ConfigurationChanged => "configuration.changed",
            Self::BackupFailed => "backup.failed",
        }
    }

    /// The source with this name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }

    /// Whether this version reads the source, so that a rule on it is evaluated: every source is
    /// read since task 314 (events and states from 313, the sampled measurements, the security
    /// events and the backups from 314). A source added later stays `false` until it is wired.
    #[must_use]
    pub const fn is_connected(self) -> bool {
        matches!(
            self,
            Self::DeviceDisconnected
                | Self::ModuleWarning
                | Self::ModuleError
                | Self::PipelineWarning
                | Self::PipelineError
                | Self::PipelineLockLost
                | Self::ReceptionSampleLoss
                | Self::ReceptionBufferOverruns
                | Self::SignalMer
                | Self::SignalChannelErrorRate
                | Self::ProductsReceived
                | Self::StorageLowSpace
                | Self::StorageCriticalSpace
                | Self::StorageUsed
                | Self::StorageRetentionExecuted
                | Self::SystemTemperature
                | Self::SystemCpu
                | Self::SystemMemory
                | Self::SecuritySignInFailed
                | Self::SecurityLockout
                | Self::ConfigurationChanged
                | Self::BackupFailed
        )
    }

    /// The conditions and thresholds a rule on this source accepts.
    #[must_use]
    pub const fn spec(self) -> AlertSourceSpec {
        match self {
            Self::DeviceDisconnected
            | Self::ModuleWarning
            | Self::ModuleError
            | Self::PipelineWarning
            | Self::PipelineError
            | Self::PipelineLockLost
            | Self::StorageLowSpace
            | Self::StorageCriticalSpace => STATE,
            Self::StorageRetentionExecuted
            | Self::SecurityLockout
            | Self::ConfigurationChanged
            | Self::BackupFailed => EVENT,
            Self::ReceptionSampleLoss => above("samples/min", 0.0, 1e12),
            Self::ReceptionBufferOverruns => above("blocks/min", 0.0, 1e9),
            Self::SignalMer => AlertSourceSpec {
                conditions: &[AlertCondition::Below],
                unit: Some("dB"),
                minimum: -20.0,
                maximum: 60.0,
            },
            Self::ProductsReceived => AlertSourceSpec {
                conditions: &[AlertCondition::Absent],
                unit: Some("min"),
                minimum: 1.0,
                maximum: 43_200.0,
            },
            Self::SystemTemperature => above("celsius", -40.0, 150.0),
            Self::SignalChannelErrorRate
            | Self::StorageUsed
            | Self::SystemCpu
            | Self::SystemMemory => above("percent", 0.0, 100.0),
            Self::SecuritySignInFailed => above("attempts/min", 0.0, 10_000.0),
        }
    }
}

impl Serialize for AlertSource {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

/// One entry of `alerts.rules`; its key is the identifier of the rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlertRule {
    /// What is watched.
    pub source: AlertSource,
    /// How it is read, one of the conditions of the source.
    pub condition: AlertCondition,
    /// The threshold, in the unit of the source; only for a condition that has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub threshold: Option<Real>,
    /// Seconds the condition must hold before the rule fires; 0 fires at once.
    pub for_seconds: u32,
    /// Severity of its alerts.
    pub severity: AlertSeverity,
    /// Whether the rule is evaluated.
    pub enabled: bool,
}

/// A daily window, in the time zone of the station, in which alerts are held back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlertQuietPeriod {
    /// First minute, `HH:MM`.
    pub from: String,
    /// End (not included), `HH:MM`; earlier than `from` ends on the next day.
    pub to: String,
    /// Days on which the window starts, from [`ALERT_DAYS`].
    pub days: Vec<String>,
}

/// `alerts.noise`: what keeps alerts from repeating too much.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlertNoise {
    /// Minutes between repeats of an alert that stays active; 0 never repeats.
    pub repeat_interval_minutes: u32,
    /// Seconds in which the alerts of one rule are joined in one; 0 joins none.
    pub grouping_seconds: u32,
    /// The quiet periods.
    pub quiet_periods: Vec<AlertQuietPeriod>,
    /// Least severity that passes during a quiet period.
    pub quiet_minimum_severity: AlertSeverity,
}

impl Default for AlertNoise {
    fn default() -> Self {
        Self {
            repeat_interval_minutes: DEFAULT_ALERT_REPEAT_MINUTES,
            grouping_seconds: DEFAULT_ALERT_GROUPING_SECONDS,
            quiet_periods: Vec::new(),
            quiet_minimum_severity: AlertSeverity::Critical,
        }
    }
}

/// `alerts` section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Alerts {
    /// The rules, by identifier.
    pub rules: BTreeMap<String, AlertRule>,
    /// The noise settings.
    pub noise: AlertNoise,
}

impl Default for Alerts {
    fn default() -> Self {
        Self {
            rules: default_alert_rules(),
            noise: AlertNoise::default(),
        }
    }
}

/// The rules a document without `alerts.rules` has: a starting point, every one disabled.
#[must_use]
pub fn default_alert_rules() -> BTreeMap<String, AlertRule> {
    use AlertCondition::{Above, Absent, Active, Occurs};
    use AlertSeverity::{Critical, Warning};
    [
        (
            "receiver-lost",
            AlertSource::DeviceDisconnected,
            Active,
            None,
            60,
            Critical,
        ),
        (
            "pipeline-error",
            AlertSource::PipelineError,
            Active,
            None,
            30,
            Critical,
        ),
        (
            "lock-lost",
            AlertSource::PipelineLockLost,
            Active,
            None,
            300,
            Warning,
        ),
        (
            "sample-loss",
            AlertSource::ReceptionSampleLoss,
            Above,
            Some(0.0),
            60,
            Warning,
        ),
        (
            "no-products",
            AlertSource::ProductsReceived,
            Absent,
            Some(120.0),
            0,
            Warning,
        ),
        (
            "low-storage",
            AlertSource::StorageLowSpace,
            Active,
            None,
            0,
            Warning,
        ),
        (
            "high-temperature",
            AlertSource::SystemTemperature,
            Above,
            Some(80.0),
            300,
            Warning,
        ),
        (
            "sign-in-failures",
            AlertSource::SecuritySignInFailed,
            Above,
            Some(5.0),
            0,
            Warning,
        ),
        (
            "backup-failed",
            AlertSource::BackupFailed,
            Occurs,
            None,
            0,
            Warning,
        ),
    ]
    .into_iter()
    .map(
        |(id, source, condition, threshold, for_seconds, severity)| {
            (
                id.to_owned(),
                AlertRule {
                    source,
                    condition,
                    threshold: threshold.map(Real),
                    for_seconds,
                    severity,
                    enabled: false,
                },
            )
        },
    )
    .collect()
}

/// Whether `text` is a time of day, `HH:MM` from `00:00` to `23:59`.
#[must_use]
pub fn is_time_of_day(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 5
        && bytes[2] == b':'
        && [0, 1, 3, 4].iter().all(|i| bytes[*i].is_ascii_digit())
        && &bytes[..2] < b"24".as_slice()
        && bytes[3] < b'6'
}

/// `alerts.rules` from a value that passed validation; `None` when it cannot be read.
pub(crate) fn alert_rules_from_value(value: &Value) -> Option<BTreeMap<String, AlertRule>> {
    value
        .as_object()?
        .iter()
        .map(|(id, entry)| Some((id.clone(), rule_from_value(entry.as_object()?)?)))
        .collect()
}

fn rule_from_value(entry: &Map<String, Value>) -> Option<AlertRule> {
    Some(AlertRule {
        source: AlertSource::from_name(entry.get("source")?.as_str()?)?,
        condition: AlertCondition::from_name(entry.get("condition")?.as_str()?)?,
        threshold: match entry.get("threshold") {
            None | Some(Value::Null) => None,
            Some(v) => Some(Real(v.as_f64()?)),
        },
        for_seconds: number(entry, "forSeconds", 0)?,
        severity: severity(entry, "severity", AlertSeverity::default())?,
        enabled: match entry.get("enabled") {
            None => false,
            Some(v) => v.as_bool()?,
        },
    })
}

/// `alerts.noise` from a value that passed validation: a missing key takes its default.
pub(crate) fn alert_noise_from_value(value: &Value) -> Option<AlertNoise> {
    let object = value.as_object()?;
    let defaults = AlertNoise::default();
    Some(AlertNoise {
        repeat_interval_minutes: number(
            object,
            "repeatIntervalMinutes",
            defaults.repeat_interval_minutes,
        )?,
        grouping_seconds: number(object, "groupingSeconds", defaults.grouping_seconds)?,
        quiet_periods: match object.get("quietPeriods") {
            None => Vec::new(),
            Some(v) => v
                .as_array()?
                .iter()
                .map(|p| period_from_value(p.as_object()?))
                .collect::<Option<_>>()?,
        },
        quiet_minimum_severity: severity(
            object,
            "quietMinimumSeverity",
            defaults.quiet_minimum_severity,
        )?,
    })
}

fn period_from_value(entry: &Map<String, Value>) -> Option<AlertQuietPeriod> {
    let text = |key: &str| Some(entry.get(key)?.as_str()?.to_owned());
    Some(AlertQuietPeriod {
        from: text("from")?,
        to: text("to")?,
        days: match entry.get("days") {
            None => ALERT_DAYS.map(str::to_owned).to_vec(),
            Some(v) => v
                .as_array()?
                .iter()
                .map(|d| d.as_str().map(str::to_owned))
                .collect::<Option<_>>()?,
        },
    })
}

fn number(object: &Map<String, Value>, key: &str, default: u32) -> Option<u32> {
    match object.get(key) {
        None => Some(default),
        Some(v) => u32::try_from(v.as_u64()?).ok(),
    }
}

fn severity(
    object: &Map<String, Value>,
    key: &str,
    default: AlertSeverity,
) -> Option<AlertSeverity> {
    match object.get(key) {
        None => Some(default),
        Some(v) => AlertSeverity::from_name(v.as_str()?),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn names_are_unique_and_read_back() {
        let names: BTreeSet<&str> = AlertSource::ALL.iter().map(|s| s.name()).collect();
        assert_eq!(names.len(), AlertSource::ALL.len());
        for source in AlertSource::ALL {
            assert_eq!(AlertSource::from_name(source.name()), Some(source));
        }
        for condition in AlertCondition::ALL {
            assert_eq!(AlertCondition::from_name(condition.name()), Some(condition));
        }
        assert_eq!(
            AlertSeverity::ALL.map(AlertSeverity::name),
            AlertSeverity::NAMES
        );
        assert!(AlertSeverity::Critical > AlertSeverity::Warning);
    }

    #[test]
    fn a_source_has_a_unit_and_a_range_exactly_when_its_conditions_take_a_threshold() {
        for source in AlertSource::ALL {
            let spec = source.spec();
            assert!(!spec.conditions.is_empty(), "{}", source.name());
            for condition in spec.conditions {
                assert_eq!(
                    condition.has_threshold(),
                    spec.unit.is_some(),
                    "{}",
                    source.name()
                );
            }
            assert_eq!(
                spec.minimum < spec.maximum,
                spec.unit.is_some(),
                "{}",
                source.name()
            );
        }
    }

    #[test]
    fn the_defaults_are_disabled_and_read_back() {
        let defaults = Alerts::default();
        assert!(!defaults.rules.is_empty());
        assert!(defaults.rules.values().all(|rule| !rule.enabled));
        let value = serde_json::to_value(&defaults).unwrap();
        assert_eq!(
            alert_rules_from_value(&value["rules"]),
            Some(defaults.rules)
        );
        assert_eq!(
            alert_noise_from_value(&value["noise"]),
            Some(defaults.noise)
        );
    }

    #[test]
    fn times_of_day_are_two_digit_hours_and_minutes() {
        for good in ["00:00", "09:30", "19:59", "23:59"] {
            assert!(is_time_of_day(good), "{good}");
        }
        for bad in [
            "", "24:00", "30:00", "9:30", "09:60", "09-30", "09:3a", "09:300", "é9:30",
        ] {
            assert!(!is_time_of_day(bad), "{bad}");
        }
    }
}
