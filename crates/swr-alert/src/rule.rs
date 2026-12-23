// SPDX-License-Identifier: GPL-3.0-or-later

//! A rule as the evaluation reads it: the condition and its threshold joined in one value, so a
//! threshold is never missing where it is needed.

use std::time::Duration;

use swr_config::{AlertCondition, AlertRule, AlertSeverity, AlertSource, Alerts};

/// When a rule holds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Trigger {
    /// The state of the source is in effect.
    Active,
    /// The event of the source happened.
    Occurs,
    /// The value is greater than this.
    Above(f64),
    /// The value is less than this.
    Below(f64),
    /// Nothing arrived for this long.
    Absent(Duration),
}

impl Trigger {
    /// The condition of the rule.
    #[must_use]
    pub const fn condition(self) -> AlertCondition {
        match self {
            Self::Active => AlertCondition::Active,
            Self::Occurs => AlertCondition::Occurs,
            Self::Above(_) => AlertCondition::Above,
            Self::Below(_) => AlertCondition::Below,
            Self::Absent(_) => AlertCondition::Absent,
        }
    }

    /// The threshold in the unit of the source (minutes for `absent`).
    #[must_use]
    pub fn threshold(self) -> Option<f64> {
        match self {
            Self::Active | Self::Occurs => None,
            Self::Above(limit) | Self::Below(limit) => Some(limit),
            Self::Absent(interval) => Some(interval.as_secs_f64() / 60.0),
        }
    }
}

/// An enabled rule.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    /// Identifier, the key of the rule in the configuration.
    pub id: String,
    /// What it watches.
    pub source: AlertSource,
    /// When it holds.
    pub trigger: Trigger,
    /// How long it must hold before it fires.
    pub hold: Duration,
    /// Severity of its alerts.
    pub severity: AlertSeverity,
}

impl Rule {
    /// The rule of a configuration entry; `None` when a condition that needs a threshold has
    /// none, or one that is not a duration, which the validation of the document refuses.
    #[must_use]
    pub fn from_config(id: &str, rule: &AlertRule) -> Option<Self> {
        let threshold = rule.threshold.map(|t| t.0);
        let trigger = match rule.condition {
            AlertCondition::Active => Trigger::Active,
            AlertCondition::Occurs => Trigger::Occurs,
            AlertCondition::Above => Trigger::Above(threshold?),
            AlertCondition::Below => Trigger::Below(threshold?),
            AlertCondition::Absent => {
                Trigger::Absent(Duration::try_from_secs_f64(threshold? * 60.0).ok()?)
            }
        };
        Some(Self {
            id: id.to_owned(),
            source: rule.source,
            trigger,
            hold: Duration::from_secs(u64::from(rule.for_seconds)),
            severity: rule.severity,
        })
    }
}

/// The enabled rules of the `alerts` section, by identifier.
#[must_use]
pub fn enabled_rules(alerts: &Alerts) -> Vec<Rule> {
    alerts
        .rules
        .iter()
        .filter(|(_, rule)| rule.enabled)
        .filter_map(|(id, rule)| Rule::from_config(id, rule))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_rules_are_all_readable_and_none_is_enabled() {
        let mut alerts = Alerts::default();
        assert_eq!(enabled_rules(&alerts), []);
        for rule in alerts.rules.values_mut() {
            rule.enabled = true;
        }
        let rules = enabled_rules(&alerts);
        assert_eq!(rules.len(), alerts.rules.len());
        let by_id = |id: &str| rules.iter().find(|r| r.id == id).cloned();
        assert_eq!(
            by_id("no-products").map(|r| r.trigger),
            Some(Trigger::Absent(Duration::from_secs(7_200)))
        );
        assert_eq!(
            by_id("high-temperature").map(|r| (r.trigger, r.hold)),
            Some((Trigger::Above(80.0), Duration::from_secs(300)))
        );
    }

    #[test]
    fn a_rule_without_the_threshold_it_needs_is_not_a_rule() {
        let mut rule = Alerts::default().rules["high-temperature"].clone();
        rule.threshold = None;
        assert_eq!(Rule::from_config("r", &rule), None);
    }
}
