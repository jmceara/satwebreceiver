// SPDX-License-Identifier: GPL-3.0-or-later

//! Retention policies of the `storage` section (task 171). Without a policy nothing received is
//! ever deleted: the default is an empty map. Each policy names the files it applies to (an area
//! and optional satellite and product type selectors) and exactly one criterion; its `action` is
//! `delete`, or `compactLossless` (task 223: products area, maximum age only; task 224 adds the
//! reduction to the same model). A policy is created disabled and is enabled only by an explicit
//! command that follows its preview (`docs/operations/retention.md`).

use std::collections::BTreeMap;

use serde::{Serialize, Serializer};
use serde_json::{Map, Value};

/// Most retention policies.
pub const MAX_RETENTION_POLICIES: usize = 32;
/// Longest policy name, in bytes.
pub const MAX_POLICY_NAME_BYTES: usize = 64;
/// Longest product type selector, in bytes (the longest layout component).
pub const MAX_PRODUCT_TYPE_BYTES: usize = 64;
/// Largest maximum age, in days (100 years).
pub const MAX_RETENTION_AGE_DAYS: u64 = 36_500;
/// Largest maximum total size, in MiB (1 PiB).
pub const MAX_RETENTION_TOTAL_MIB: u64 = 1 << 30;
/// Largest maximum number of files.
pub const MAX_RETENTION_FILES: u64 = 1_000_000_000;
/// Default interval of the scheduled evaluation, in minutes.
pub const DEFAULT_RETENTION_INTERVAL_MINUTES: u64 = 60;
/// Shortest interval of the scheduled evaluation, in minutes.
pub const MIN_RETENTION_INTERVAL_MINUTES: u64 = 5;
/// Longest interval of the scheduled evaluation, in minutes (one week).
pub const MAX_RETENTION_INTERVAL_MINUTES: u64 = 10_080;

/// The criterion keys of a policy; a policy has exactly one of them.
pub const CRITERION_KEYS: [&str; 3] = ["maxAgeDays", "maxTotalMib", "maxFiles"];

/// What a policy does to the files it selects: `delete` (task 171) removes them, `compactLossless`
/// (task 223, ADR-021 item 3) re-encodes an image original into a smaller lossless file after
/// checking that its pixels are identical. The name `reduce` (task 224) is reserved and refused
/// as not implemented.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RetentionAction {
    /// The file, its reference and its dependants are removed.
    #[default]
    Delete,
    /// The image original is stored again as lossless WebP when that is smaller and its pixels are
    /// identical.
    CompactLossless,
}

impl RetentionAction {
    /// The accepted names.
    pub const NAMES: [&'static str; 2] = ["delete", "compactLossless"];
    /// Names reserved for later tasks: refused as not implemented.
    pub const RESERVED: [&'static str; 1] = ["reduce"];

    /// The name written in the file.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Delete => "delete",
            Self::CompactLossless => "compactLossless",
        }
    }

    /// The action with this name.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "delete" => Some(Self::Delete),
            "compactLossless" => Some(Self::CompactLossless),
            _ => None,
        }
    }
}

/// The storage areas a policy applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetentionArea {
    /// The received originals.
    Products,
    /// The derived versions.
    Derived,
    /// Both.
    All,
}

impl RetentionArea {
    /// The accepted names.
    pub const NAMES: [&'static str; 3] = ["products", "derived", "all"];

    /// The name written in the file.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Products => "products",
            Self::Derived => "derived",
            Self::All => "all",
        }
    }

    /// The area with this name.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "products" => Some(Self::Products),
            "derived" => Some(Self::Derived),
            "all" => Some(Self::All),
            _ => None,
        }
    }
}

/// The one criterion of a policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetentionCriterion {
    /// Files whose product time is older than this many days.
    MaxAgeDays(u64),
    /// The oldest files beyond this total size of the target, in MiB.
    MaxTotalMib(u64),
    /// The oldest files beyond this number of files in the target.
    MaxFiles(u64),
}

impl RetentionCriterion {
    /// The key of the criterion in the file.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::MaxAgeDays(_) => "maxAgeDays",
            Self::MaxTotalMib(_) => "maxTotalMib",
            Self::MaxFiles(_) => "maxFiles",
        }
    }

    /// The limit of the criterion, in its unit.
    #[must_use]
    pub const fn limit(self) -> u64 {
        match self {
            Self::MaxAgeDays(n) | Self::MaxTotalMib(n) | Self::MaxFiles(n) => n,
        }
    }

    /// The accepted limits of the criterion with `key`.
    #[must_use]
    pub fn bounds(key: &str) -> Option<(u64, u64)> {
        match key {
            "maxAgeDays" => Some((1, MAX_RETENTION_AGE_DAYS)),
            "maxTotalMib" => Some((1, MAX_RETENTION_TOTAL_MIB)),
            "maxFiles" => Some((1, MAX_RETENTION_FILES)),
            _ => None,
        }
    }

    /// The criterion with `key` and `limit`.
    #[must_use]
    pub fn from_key(key: &str, limit: u64) -> Option<Self> {
        match key {
            "maxAgeDays" => Some(Self::MaxAgeDays(limit)),
            "maxTotalMib" => Some(Self::MaxTotalMib(limit)),
            "maxFiles" => Some(Self::MaxFiles(limit)),
            _ => None,
        }
    }

    /// `key=limit`, the text the audit records.
    #[must_use]
    pub fn describe(self) -> String {
        format!("{}={}", self.key(), self.limit())
    }
}

/// One retention policy; its identifier is its key in `storage.retentionPolicies`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetentionPolicy {
    /// Name shown to the operator.
    pub name: String,
    /// Whether the policy runs. A policy is created disabled.
    pub enabled: bool,
    /// What the policy does to the files it selects.
    pub action: RetentionAction,
    /// The areas it applies to.
    pub area: RetentionArea,
    /// Only the files of this satellite profile, when set.
    pub satellite: Option<String>,
    /// Only the files of this product type, when set.
    pub product_type: Option<String>,
    /// Only the derived versions made by this rule of automatic enhanced products (task 249), when
    /// set.
    pub rule: Option<String>,
    /// The criterion.
    pub criterion: RetentionCriterion,
}

impl RetentionPolicy {
    /// The policy as written in the file.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("name".to_owned(), Value::from(self.name.clone()));
        map.insert("enabled".to_owned(), Value::Bool(self.enabled));
        map.insert("action".to_owned(), Value::from(self.action.name()));
        map.insert("area".to_owned(), Value::from(self.area.name()));
        map.insert(
            "satellite".to_owned(),
            self.satellite.clone().map_or(Value::Null, Value::from),
        );
        map.insert(
            "productType".to_owned(),
            self.product_type.clone().map_or(Value::Null, Value::from),
        );
        if let Some(rule) = &self.rule {
            map.insert("rule".to_owned(), Value::from(rule.clone()));
        }
        map.insert(
            self.criterion.key().to_owned(),
            Value::from(self.criterion.limit()),
        );
        Value::Object(map)
    }

    /// Whether `other` selects the same files with the same kind of criterion and action: two
    /// such policies would contradict each other (which limit applies is ambiguous).
    #[must_use]
    pub fn contradicts(&self, other: &Self) -> bool {
        self.action == other.action
            && self.area == other.area
            && self.satellite == other.satellite
            && self.product_type == other.product_type
            && self.rule == other.rule
            && self.criterion.key() == other.criterion.key()
    }
}

impl Serialize for RetentionPolicy {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_value().serialize(serializer)
    }
}

/// A product type selector: the characters of a layout component (`[A-Za-z0-9._-]`), not
/// starting with `.`, `_` or `-`, at most [`MAX_PRODUCT_TYPE_BYTES`].
#[must_use]
pub fn is_product_type(text: &str) -> bool {
    let bytes = text.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= MAX_PRODUCT_TYPE_BYTES
        && bytes[0].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// The policies of `storage.retentionPolicies` from a value that passed validation; `None` when
/// it does not have the expected shape.
pub(crate) fn policies_from_value(value: &Value) -> Option<BTreeMap<String, RetentionPolicy>> {
    value
        .as_object()?
        .iter()
        .map(|(id, entry)| Some((id.clone(), policy_from_value(entry.as_object()?)?)))
        .collect()
}

/// One policy from an object that passed validation.
fn policy_from_value(entry: &Map<String, Value>) -> Option<RetentionPolicy> {
    let optional_text = |key: &str| match entry.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(text)) => Some(Some(text.clone())),
        Some(_) => None,
    };
    let mut criteria = CRITERION_KEYS
        .iter()
        .filter_map(|key| Some((*key, entry.get(*key)?)));
    let (key, limit) = criteria.next()?;
    if criteria.next().is_some() {
        return None;
    }
    Some(RetentionPolicy {
        name: entry.get("name")?.as_str()?.to_owned(),
        enabled: match entry.get("enabled") {
            None => false,
            Some(value) => value.as_bool()?,
        },
        action: match entry.get("action") {
            None => RetentionAction::Delete,
            Some(value) => RetentionAction::parse(value.as_str()?)?,
        },
        area: RetentionArea::parse(entry.get("area")?.as_str()?)?,
        satellite: optional_text("satellite")?,
        product_type: optional_text("productType")?,
        rule: optional_text("rule")?,
        criterion: RetentionCriterion::from_key(key, limit.as_u64()?)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_policy_round_trips_and_the_action_defaults_to_delete() {
        let value = serde_json::json!({
            "old-images": {
                "name": "Old images", "enabled": true, "action": "delete", "area": "products",
                "satellite": "goes-19", "productType": "image", "maxAgeDays": 30
            },
            "cap": {
                "name": "Cap", "enabled": false, "action": "delete", "area": "all",
                "satellite": null, "productType": null, "maxTotalMib": 1024
            }
        });
        let policies = policies_from_value(&value).unwrap();
        assert_eq!(
            policies["old-images"].criterion,
            RetentionCriterion::MaxAgeDays(30)
        );
        assert_eq!(serde_json::to_value(&policies).unwrap(), value);
        let minimal = serde_json::json!({
            "a": { "name": "A", "area": "derived", "maxFiles": 10 }
        });
        let policies = policies_from_value(&minimal).unwrap();
        assert_eq!(policies["a"].action, RetentionAction::Delete);
        assert!(
            !policies["a"].enabled,
            "a policy without the flag is disabled"
        );
        assert_eq!(policies["a"].satellite, None);
    }

    #[test]
    fn the_compaction_action_round_trips() {
        let value = serde_json::json!({
            "compact": {
                "name": "Compact", "enabled": false, "action": "compactLossless", "area": "products",
                "satellite": null, "productType": "image-abi", "maxAgeDays": 30
            }
        });
        let policies = policies_from_value(&value).unwrap();
        assert_eq!(policies["compact"].action, RetentionAction::CompactLossless);
        assert_eq!(RetentionAction::CompactLossless.name(), "compactLossless");
        assert_eq!(serde_json::to_value(&policies).unwrap(), value);
    }

    #[test]
    fn a_policy_needs_exactly_one_criterion_and_a_known_action() {
        for entry in [
            serde_json::json!({ "a": { "name": "A", "area": "all" } }),
            serde_json::json!({ "a": { "name": "A", "area": "all", "maxFiles": 1, "maxAgeDays": 2 } }),
            serde_json::json!({ "a": { "name": "A", "area": "all", "maxFiles": 1, "action": "reduce" } }),
            serde_json::json!({ "a": { "name": "A", "area": "nowhere", "maxFiles": 1 } }),
        ] {
            assert_eq!(policies_from_value(&entry), None, "{entry}");
        }
    }

    #[test]
    fn contradiction_is_the_same_target_and_kind_of_criterion() {
        let base = RetentionPolicy {
            name: "a".to_owned(),
            enabled: false,
            action: RetentionAction::Delete,
            area: RetentionArea::Products,
            satellite: None,
            product_type: None,
            rule: None,
            criterion: RetentionCriterion::MaxFiles(10),
        };
        let other_limit = RetentionPolicy {
            criterion: RetentionCriterion::MaxFiles(20),
            ..base.clone()
        };
        assert!(base.contradicts(&other_limit));
        let other_kind = RetentionPolicy {
            criterion: RetentionCriterion::MaxAgeDays(20),
            ..base.clone()
        };
        assert!(!base.contradicts(&other_kind));
        let other_target = RetentionPolicy {
            satellite: Some("goes-19".to_owned()),
            ..other_limit
        };
        assert!(!base.contradicts(&other_target));
        let other_rule = RetentionPolicy {
            rule: Some("fc".to_owned()),
            ..base.clone()
        };
        assert!(!base.contradicts(&other_rule));
    }

    #[test]
    fn a_rule_selector_round_trips_and_is_written_only_when_set() {
        let value = serde_json::json!({
            "fc": {
                "name": "False colour", "enabled": false, "action": "delete", "area": "derived",
                "satellite": null, "productType": "enhanced", "rule": "fc", "maxAgeDays": 7
            }
        });
        let policies = policies_from_value(&value).unwrap();
        assert_eq!(policies["fc"].rule.as_deref(), Some("fc"));
        assert_eq!(serde_json::to_value(&policies).unwrap(), value);
    }

    #[test]
    fn product_types_are_layout_components() {
        assert!(is_product_type("emwin-text"));
        assert!(is_product_type("FD.CH13"));
        for bad in ["", "-a", ".a", "a/b", "a b", &"x".repeat(65)] {
            assert!(!is_product_type(bad), "{bad}");
        }
    }
}
