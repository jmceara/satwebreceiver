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
/// Shortest maximum age, in minutes.
pub const MIN_RETENTION_AGE_MINUTES: u64 = 5;
/// Largest maximum age, in minutes (100 years).
pub const MAX_RETENTION_AGE_MINUTES: u64 = MAX_RETENTION_AGE_DAYS * 1_440;
/// Shortest schedule of one policy, in minutes.
pub const MIN_RETENTION_SCHEDULE_MINUTES: u64 = 5;
/// Longest schedule of one policy, in minutes (52 weeks).
pub const MAX_RETENTION_SCHEDULE_MINUTES: u64 = 52 * 10_080;
/// Most satellites, product types or statuses one policy names.
pub const MAX_POLICY_SELECTORS: usize = 64;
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
pub const CRITERION_KEYS: [&str; 3] = ["maxAge", "maxTotalMib", "maxFiles"];
/// The key of the maximum age before task 257 (a number of days): still read, converted to
/// `maxAge`, and never written.
pub const LEGACY_AGE_KEY: &str = "maxAgeDays";

/// The unit of a period: a maximum age or the schedule of a policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeriodUnit {
    /// Minutes.
    Minutes,
    /// Hours.
    Hours,
    /// Days.
    Days,
    /// Weeks.
    Weeks,
}

impl PeriodUnit {
    /// The accepted names.
    pub const NAMES: [&'static str; 4] = ["minutes", "hours", "days", "weeks"];

    /// The name written in the file.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Minutes => "minutes",
            Self::Hours => "hours",
            Self::Days => "days",
            Self::Weeks => "weeks",
        }
    }

    /// The unit with this name.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "minutes" => Some(Self::Minutes),
            "hours" => Some(Self::Hours),
            "days" => Some(Self::Days),
            "weeks" => Some(Self::Weeks),
            _ => None,
        }
    }

    /// How many minutes one unit is.
    #[must_use]
    pub const fn minutes(self) -> u64 {
        match self {
            Self::Minutes => 1,
            Self::Hours => 60,
            Self::Days => 1_440,
            Self::Weeks => 10_080,
        }
    }
}

/// A length of time in one unit: `{ "value": 12, "unit": "hours" }` for an age, `{ "every": 1,
/// "unit": "hours" }` for a schedule (the count key differs, the meaning does not).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Period {
    /// How many units.
    pub value: u64,
    /// The unit.
    pub unit: PeriodUnit,
}

impl Period {
    /// `value` units.
    #[must_use]
    pub const fn new(value: u64, unit: PeriodUnit) -> Self {
        Self { value, unit }
    }

    /// `value` days.
    #[must_use]
    pub const fn days(value: u64) -> Self {
        Self::new(value, PeriodUnit::Days)
    }

    /// The length in minutes (saturating).
    #[must_use]
    pub const fn minutes(self) -> u64 {
        self.value.saturating_mul(self.unit.minutes())
    }

    /// The length as a duration.
    #[must_use]
    pub const fn duration(self) -> std::time::Duration {
        std::time::Duration::from_secs(self.minutes().saturating_mul(60))
    }

    /// `12 hours`, the text the audit and the digest record.
    #[must_use]
    pub fn describe(self) -> String {
        format!("{} {}", self.value, self.unit.name())
    }

    /// Whether the length is a valid maximum age.
    #[must_use]
    pub const fn is_valid_age(self) -> bool {
        let minutes = self.minutes();
        minutes >= MIN_RETENTION_AGE_MINUTES && minutes <= MAX_RETENTION_AGE_MINUTES
    }

    /// Whether the length is a valid schedule.
    #[must_use]
    pub const fn is_valid_schedule(self) -> bool {
        let minutes = self.minutes();
        minutes >= MIN_RETENTION_SCHEDULE_MINUTES && minutes <= MAX_RETENTION_SCHEDULE_MINUTES
    }
}

/// The reception status a policy can select (task 257); a product that is in progress or whose
/// status is unknown is never selected, whatever the policy says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RetentionStatus {
    /// The product arrived whole.
    Complete,
    /// Part of the product is missing or was filled.
    Incomplete,
}

impl RetentionStatus {
    /// The accepted names.
    pub const NAMES: [&'static str; 2] = ["complete", "incomplete"];

    /// The name written in the file and stored in the index.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::Incomplete => "incomplete",
        }
    }

    /// The status with this name.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "complete" => Some(Self::Complete),
            "incomplete" => Some(Self::Incomplete),
            _ => None,
        }
    }
}

/// The smallest age a `reduce` policy accepts, in days (ADR-021 item 4).
pub const MIN_REDUCE_AGE_DAYS: u64 = 7;
/// The accepted JPEG qualities of a `reduce` policy.
pub const REDUCE_QUALITY_RANGE: (u8, u8) = (60, 95);
/// The accepted divisors of the width and height.
pub const REDUCE_DIVISORS: [u8; 3] = [1, 2, 4];

/// How a reduced original is encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReduceEncoding {
    /// Lossy JPEG at this quality (60 to 95).
    Jpeg(u8),
    /// Lossless WebP of the display values (only with a divisor above 1).
    WebpLossless,
}

/// The parameters of a `reduce` policy (task 224, ADR-021 item 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReduceParams {
    /// Width and height are divided by this: 1, 2 or 4.
    pub scale_divisor: u8,
    /// The encoding of the reduced file.
    pub encoding: ReduceEncoding,
}

impl ReduceParams {
    /// Whether the combination is accepted: a divisor of 1 with the lossless encoding changes
    /// nothing a loss could justify (that is the lossless compaction, task 223).
    #[must_use]
    pub fn is_valid(self) -> bool {
        REDUCE_DIVISORS.contains(&self.scale_divisor)
            && match self.encoding {
                ReduceEncoding::Jpeg(quality) => {
                    (REDUCE_QUALITY_RANGE.0..=REDUCE_QUALITY_RANGE.1).contains(&quality)
                }
                ReduceEncoding::WebpLossless => self.scale_divisor > 1,
            }
    }

    /// The name of the encoding in the file.
    #[must_use]
    pub const fn encoding_name(self) -> &'static str {
        match self.encoding {
            ReduceEncoding::Jpeg(_) => "jpeg",
            ReduceEncoding::WebpLossless => "webpLossless",
        }
    }
}

/// What a policy does to the files it selects: `delete` (task 171) removes them, `compactLossless`
/// (task 223, ADR-021 item 3) re-encodes an image original into a smaller lossless file after
/// checking that its pixels are identical, and `reduce` (task 224, ADR-021 item 4) replaces an
/// image original by a version of lower resolution and/or JPEG quality: irreversible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RetentionAction {
    /// The file, its reference and its dependants are removed.
    #[default]
    Delete,
    /// The image original is stored again as lossless WebP when that is smaller and its pixels are
    /// identical.
    CompactLossless,
    /// The image original is replaced by a reduced version.
    Reduce(ReduceParams),
}

impl RetentionAction {
    /// The accepted names.
    pub const NAMES: [&'static str; 3] = ["delete", "compactLossless", "reduce"];

    /// The name written in the file.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Delete => "delete",
            Self::CompactLossless => "compactLossless",
            Self::Reduce(_) => "reduce",
        }
    }

    /// The action with this name; `reduce` is parsed with its parameters by the policy
    /// ([`Self::parse_reduce`]).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "delete" => Some(Self::Delete),
            "compactLossless" => Some(Self::CompactLossless),
            _ => None,
        }
    }

    /// The `reduce` action from the keys of a policy entry (`scaleDivisor`, `encoding`,
    /// `quality`); `None` when one is missing or has the wrong type. The combination is checked
    /// by [`ReduceParams::is_valid`].
    #[must_use]
    pub fn parse_reduce(entry: &Map<String, Value>) -> Option<Self> {
        let scale_divisor = u8::try_from(entry.get("scaleDivisor")?.as_u64()?).ok()?;
        let encoding = match entry.get("encoding")?.as_str()? {
            "jpeg" => ReduceEncoding::Jpeg(u8::try_from(entry.get("quality")?.as_u64()?).ok()?),
            "webpLossless" => ReduceEncoding::WebpLossless,
            _ => return None,
        };
        Some(Self::Reduce(ReduceParams {
            scale_divisor,
            encoding,
        }))
    }

    /// The parameters of a `reduce` action.
    #[must_use]
    pub const fn reduce(self) -> Option<ReduceParams> {
        match self {
            Self::Reduce(params) => Some(params),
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
    /// Files whose product time is older than this period.
    MaxAge(Period),
    /// The oldest files beyond this total size of the target, in MiB.
    MaxTotalMib(u64),
    /// The oldest files beyond this number of files in the target.
    MaxFiles(u64),
}

impl RetentionCriterion {
    /// The maximum age of `days` days.
    #[must_use]
    pub const fn days(days: u64) -> Self {
        Self::MaxAge(Period::days(days))
    }

    /// The key of the criterion in the file.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::MaxAge(_) => "maxAge",
            Self::MaxTotalMib(_) => "maxTotalMib",
            Self::MaxFiles(_) => "maxFiles",
        }
    }

    /// The accepted limits of a size or count criterion (`None` for the age, which is a period).
    #[must_use]
    pub fn bounds(key: &str) -> Option<(u64, u64)> {
        match key {
            "maxTotalMib" => Some((1, MAX_RETENTION_TOTAL_MIB)),
            "maxFiles" => Some((1, MAX_RETENTION_FILES)),
            _ => None,
        }
    }

    /// `key=limit`, the text the audit records (`maxAge=12 hours`, `maxFiles=100`).
    #[must_use]
    pub fn describe(self) -> String {
        match self {
            Self::MaxAge(period) => format!("maxAge={}", period.describe()),
            Self::MaxTotalMib(n) | Self::MaxFiles(n) => format!("{}={n}", self.key()),
        }
    }

    fn to_value(self) -> Value {
        match self {
            Self::MaxAge(period) => {
                let mut map = Map::new();
                map.insert("value".to_owned(), Value::from(period.value));
                map.insert("unit".to_owned(), Value::from(period.unit.name()));
                Value::Object(map)
            }
            Self::MaxTotalMib(n) | Self::MaxFiles(n) => Value::from(n),
        }
    }
}

/// One retention policy; its identifier is its key in `storage.retentionPolicies`. The selectors
/// are sets: empty means all (task 257; before it a policy had one optional satellite and one
/// optional product type, still read and converted).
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
    /// Only the files of these satellite profiles; empty: every satellite. Sorted, no repeats.
    pub satellites: Vec<String>,
    /// Only the files of these product types; empty: every type. Sorted, no repeats.
    pub product_types: Vec<String>,
    /// Only the files in one of these reception statuses; empty: any status that is not in
    /// progress or unknown (those are never selected).
    pub statuses: Vec<RetentionStatus>,
    /// Only the derived versions made by this rule of automatic enhanced products (task 249), when
    /// set.
    pub rule: Option<String>,
    /// The criterion.
    pub criterion: RetentionCriterion,
    /// How often the policy runs; `None`: every `storage.retentionIntervalMinutes`.
    pub schedule: Option<Period>,
}

/// The rules of automatic enhanced products that make the large `GeoColor` and `GeoFusion` USRG
/// composites (task 381).
pub const COMPOSITE_RULES: [&str; 4] = [
    "usrg-geocolor",
    "usrg-geofusion",
    "usrg-geocolor-himawari9",
    "usrg-geofusion-himawari9",
];

/// Days the composites are kept by default (task 431): two composites of about 49 MB for each
/// full disk every 30 minutes are close to 5 GB a day, so two days are about 10 GB.
pub const COMPOSITE_RETENTION_DAYS: u64 = 2;

/// The policies of a configuration that has no `storage.retentionPolicies` key (task 431): one
/// enabled age policy for each composite rule, keyed `composite-<rule>`, over the derived
/// versions that rule made, and nothing else. A file that has the key (even `{}`) replaces them,
/// so the administrator can change or remove them.
#[must_use]
pub fn default_composite_policies() -> BTreeMap<String, RetentionPolicy> {
    COMPOSITE_RULES
        .iter()
        .map(|rule| {
            (
                format!("composite-{rule}"),
                RetentionPolicy {
                    name: format!("Short retention: {rule}"),
                    enabled: true,
                    action: RetentionAction::Delete,
                    area: RetentionArea::Derived,
                    satellites: Vec::new(),
                    product_types: Vec::new(),
                    statuses: Vec::new(),
                    rule: Some((*rule).to_owned()),
                    criterion: RetentionCriterion::days(COMPOSITE_RETENTION_DAYS),
                    schedule: None,
                },
            )
        })
        .collect()
}

impl RetentionPolicy {
    /// The policy as written in the file (the shape of task 257).
    #[must_use]
    pub fn to_value(&self) -> Value {
        let texts = |list: &[String]| Value::Array(list.iter().cloned().map(Value::from).collect());
        let mut map = Map::new();
        map.insert("name".to_owned(), Value::from(self.name.clone()));
        map.insert("enabled".to_owned(), Value::Bool(self.enabled));
        map.insert("action".to_owned(), Value::from(self.action.name()));
        if let RetentionAction::Reduce(params) = self.action {
            map.insert("scaleDivisor".to_owned(), Value::from(params.scale_divisor));
            map.insert("encoding".to_owned(), Value::from(params.encoding_name()));
            if let ReduceEncoding::Jpeg(quality) = params.encoding {
                map.insert("quality".to_owned(), Value::from(quality));
            }
        }
        map.insert("area".to_owned(), Value::from(self.area.name()));
        map.insert("satellites".to_owned(), texts(&self.satellites));
        map.insert("productTypes".to_owned(), texts(&self.product_types));
        map.insert(
            "statuses".to_owned(),
            Value::Array(
                self.statuses
                    .iter()
                    .map(|status| Value::from(status.name()))
                    .collect(),
            ),
        );
        if let Some(rule) = &self.rule {
            map.insert("rule".to_owned(), Value::from(rule.clone()));
        }
        map.insert(self.criterion.key().to_owned(), self.criterion.to_value());
        if let Some(schedule) = self.schedule {
            let mut every = Map::new();
            every.insert("every".to_owned(), Value::from(schedule.value));
            every.insert("unit".to_owned(), Value::from(schedule.unit.name()));
            map.insert("schedule".to_owned(), Value::Object(every));
        }
        Value::Object(map)
    }

    /// Whether `other` selects the same files with the same kind of criterion and action: two
    /// such policies would contradict each other (which limit applies is ambiguous).
    #[must_use]
    pub fn contradicts(&self, other: &Self) -> bool {
        self.action.name() == other.action.name()
            && self.area == other.area
            && self.satellites == other.satellites
            && self.product_types == other.product_types
            && self.statuses == other.statuses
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

/// A period from `{ <count_key>: n, "unit": name }`.
pub(crate) fn period_from_value(value: &Value, count_key: &str) -> Option<Period> {
    let object = value.as_object()?;
    Some(Period::new(
        object.get(count_key)?.as_u64()?,
        PeriodUnit::parse(object.get("unit")?.as_str()?)?,
    ))
}

/// A selector as a sorted list without repeats from the new key (a list) or the old key (one
/// text or null); `None` when the shape is wrong or both are present.
fn selector_set(entry: &Map<String, Value>, new_key: &str, old_key: &str) -> Option<Vec<String>> {
    let mut list = match (entry.get(new_key), entry.get(old_key)) {
        (Some(Value::Array(items)), None | Some(Value::Null)) => items
            .iter()
            .map(|item| item.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()?,
        (None | Some(Value::Null), Some(Value::String(text))) => vec![text.clone()],
        (None | Some(Value::Null), None | Some(Value::Null)) => Vec::new(),
        _ => return None,
    };
    list.sort();
    list.dedup();
    Some(list)
}

/// One policy from an object that passed validation, in the new shape or in the one before task
/// 257 (`satellite`, `productType`, `maxAgeDays`).
fn policy_from_value(entry: &Map<String, Value>) -> Option<RetentionPolicy> {
    let optional_text = |key: &str| match entry.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(text)) => Some(Some(text.clone())),
        Some(_) => None,
    };
    let mut criteria = CRITERION_KEYS
        .iter()
        .copied()
        .chain([LEGACY_AGE_KEY])
        .filter_map(|key| Some((key, entry.get(key)?)));
    let (key, limit) = criteria.next()?;
    if criteria.next().is_some() {
        return None;
    }
    let criterion = match key {
        "maxAge" => RetentionCriterion::MaxAge(period_from_value(limit, "value")?),
        LEGACY_AGE_KEY => RetentionCriterion::days(limit.as_u64()?),
        "maxTotalMib" => RetentionCriterion::MaxTotalMib(limit.as_u64()?),
        "maxFiles" => RetentionCriterion::MaxFiles(limit.as_u64()?),
        _ => return None,
    };
    let mut statuses = match entry.get("statuses") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| RetentionStatus::parse(item.as_str()?))
            .collect::<Option<Vec<_>>>()?,
        Some(_) => return None,
    };
    statuses.sort();
    statuses.dedup();
    Some(RetentionPolicy {
        name: entry.get("name")?.as_str()?.to_owned(),
        enabled: match entry.get("enabled") {
            None => false,
            Some(value) => value.as_bool()?,
        },
        action: match entry.get("action") {
            None => RetentionAction::Delete,
            Some(value) if value.as_str() == Some("reduce") => {
                RetentionAction::parse_reduce(entry)?
            }
            Some(value) => RetentionAction::parse(value.as_str()?)?,
        },
        area: RetentionArea::parse(entry.get("area")?.as_str()?)?,
        satellites: selector_set(entry, "satellites", "satellite")?,
        product_types: selector_set(entry, "productTypes", "productType")?,
        statuses,
        rule: optional_text("rule")?,
        criterion,
        schedule: match entry.get("schedule") {
            None | Some(Value::Null) => None,
            Some(value) => Some(period_from_value(value, "every")?),
        },
    })
}

/// The entry of a policy in the shape written since task 257, converted from the shape before it
/// (`satellite`, `productType`, `maxAgeDays`) when it can be read; an entry that cannot be read
/// (it will fail the validation, which names the field) is returned as it is. The flag is kept.
#[must_use]
pub fn normalize_policy_entry(entry: &Map<String, Value>) -> Map<String, Value> {
    match policy_from_value(entry) {
        Some(policy) => match policy.to_value() {
            Value::Object(mut map) => {
                // `enabled` absent stays absent: the caller decides the flag.
                if !entry.contains_key("enabled") {
                    map.remove("enabled");
                }
                map
            }
            _ => entry.clone(),
        },
        None => entry.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_policy_round_trips_and_the_action_defaults_to_delete() {
        let value = serde_json::json!({
            "old-images": {
                "name": "Old images", "enabled": true, "action": "delete", "area": "products",
                "satellites": ["goes-18", "goes-19"], "productTypes": ["image-abi"],
                "statuses": ["incomplete"], "maxAge": { "value": 12, "unit": "hours" },
                "schedule": { "every": 30, "unit": "minutes" }
            },
            "cap": {
                "name": "Cap", "enabled": false, "action": "delete", "area": "all",
                "satellites": [], "productTypes": [], "statuses": [], "maxTotalMib": 1024
            }
        });
        let policies = policies_from_value(&value).unwrap();
        assert_eq!(
            policies["old-images"].criterion,
            RetentionCriterion::MaxAge(Period::new(12, PeriodUnit::Hours))
        );
        assert_eq!(
            policies["old-images"].schedule,
            Some(Period::new(30, PeriodUnit::Minutes))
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
        assert!(policies["a"].satellites.is_empty() && policies["a"].schedule.is_none());
    }

    #[test]
    fn the_shape_before_task_257_is_read_and_written_in_the_new_shape() {
        let old = serde_json::json!({
            "old-images": {
                "name": "Old images", "enabled": true, "action": "delete", "area": "products",
                "satellite": "goes-19", "productType": "image", "maxAgeDays": 30
            },
            "cap": {
                "name": "Cap", "enabled": false, "area": "all",
                "satellite": null, "productType": null, "maxTotalMib": 1024
            }
        });
        let policies = policies_from_value(&old).unwrap();
        assert_eq!(policies["old-images"].satellites, ["goes-19"]);
        assert_eq!(policies["old-images"].product_types, ["image"]);
        assert_eq!(
            policies["old-images"].criterion,
            RetentionCriterion::days(30)
        );
        assert_eq!(policies["cap"].satellites.len(), 0);
        let written = serde_json::to_value(&policies).unwrap();
        assert_eq!(
            written["old-images"]["satellites"],
            serde_json::json!(["goes-19"])
        );
        assert_eq!(
            written["old-images"]["maxAge"],
            serde_json::json!({ "value": 30, "unit": "days" })
        );
        for old_key in ["satellite", "productType", "maxAgeDays"] {
            assert!(written["old-images"].get(old_key).is_none(), "{old_key}");
        }
        // Writing and reading again changes nothing.
        assert_eq!(policies_from_value(&written).unwrap(), policies);
    }

    #[test]
    fn the_old_and_the_new_key_of_one_selector_do_not_mix() {
        for entry in [
            serde_json::json!({ "a": { "name": "A", "area": "all", "maxFiles": 1,
                "satellite": "a", "satellites": ["a"] } }),
            serde_json::json!({ "a": { "name": "A", "area": "all", "maxAge": { "value": 1, "unit": "days" },
                "maxAgeDays": 1 } }),
        ] {
            assert_eq!(policies_from_value(&entry), None, "{entry}");
        }
    }

    #[test]
    fn the_selector_sets_are_sorted_without_repeats() {
        let value = serde_json::json!({
            "a": { "name": "A", "area": "all", "maxFiles": 1,
                   "satellites": ["goes-19", "goes-18", "goes-19"],
                   "statuses": ["incomplete", "complete", "incomplete"] }
        });
        let policy = &policies_from_value(&value).unwrap()["a"];
        assert_eq!(policy.satellites, ["goes-18", "goes-19"]);
        assert_eq!(
            policy.statuses,
            [RetentionStatus::Complete, RetentionStatus::Incomplete]
        );
    }

    #[test]
    fn a_period_is_counted_in_minutes_and_bounded() {
        assert_eq!(Period::new(2, PeriodUnit::Weeks).minutes(), 20_160);
        assert!(!Period::new(4, PeriodUnit::Minutes).is_valid_age());
        assert!(Period::new(5, PeriodUnit::Minutes).is_valid_age());
        assert!(Period::days(MAX_RETENTION_AGE_DAYS).is_valid_age());
        assert!(!Period::days(MAX_RETENTION_AGE_DAYS + 1).is_valid_age());
        assert!(Period::new(52, PeriodUnit::Weeks).is_valid_schedule());
        assert!(!Period::new(53, PeriodUnit::Weeks).is_valid_schedule());
        assert!(!Period::new(4, PeriodUnit::Minutes).is_valid_schedule());
        assert!(!Period::new(u64::MAX, PeriodUnit::Weeks).is_valid_age());
        assert_eq!(Period::new(12, PeriodUnit::Hours).describe(), "12 hours");
    }

    #[test]
    fn the_compaction_action_round_trips() {
        let value = serde_json::json!({
            "compact": {
                "name": "Compact", "enabled": false, "action": "compactLossless", "area": "products",
                "satellites": [], "productTypes": ["image-abi"], "statuses": [],
                "maxAge": { "value": 30, "unit": "days" }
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
            serde_json::json!({ "a": { "name": "A", "area": "all", "maxFiles": 1, "action": "shred" } }),
            serde_json::json!({ "a": { "name": "A", "area": "nowhere", "maxFiles": 1 } }),
            serde_json::json!({ "a": { "name": "A", "area": "all", "maxFiles": 1, "statuses": ["lost"] } }),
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
            satellites: Vec::new(),
            product_types: Vec::new(),
            statuses: Vec::new(),
            rule: None,
            criterion: RetentionCriterion::MaxFiles(10),
            schedule: None,
        };
        let other_limit = RetentionPolicy {
            criterion: RetentionCriterion::MaxFiles(20),
            ..base.clone()
        };
        assert!(base.contradicts(&other_limit));
        // The schedule is how often, not what: it does not make two policies different.
        let other_schedule = RetentionPolicy {
            schedule: Some(Period::days(1)),
            ..other_limit.clone()
        };
        assert!(base.contradicts(&other_schedule));
        let other_kind = RetentionPolicy {
            criterion: RetentionCriterion::days(20),
            ..base.clone()
        };
        assert!(!base.contradicts(&other_kind));
        let other_target = RetentionPolicy {
            satellites: vec!["goes-19".to_owned()],
            ..other_limit.clone()
        };
        assert!(!base.contradicts(&other_target));
        // Two policies over different sets of types select different files.
        let types_a = RetentionPolicy {
            product_types: vec!["a".to_owned(), "b".to_owned()],
            ..base.clone()
        };
        let types_b = RetentionPolicy {
            product_types: vec!["a".to_owned()],
            ..base.clone()
        };
        assert!(!types_a.contradicts(&types_b));
        assert!(types_a.contradicts(&types_a.clone()));
        let other_status = RetentionPolicy {
            statuses: vec![RetentionStatus::Incomplete],
            ..base.clone()
        };
        assert!(!base.contradicts(&other_status));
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
                "satellites": [], "productTypes": ["enhanced"], "statuses": [], "rule": "fc",
                "maxAge": { "value": 7, "unit": "days" }
            }
        });
        let policies = policies_from_value(&value).unwrap();
        assert_eq!(policies["fc"].rule.as_deref(), Some("fc"));
        assert_eq!(serde_json::to_value(&policies).unwrap(), value);
    }

    #[test]
    fn an_entry_is_normalized_to_the_new_shape_and_an_unreadable_one_is_left_alone() {
        let old = serde_json::json!({
            "name": "A", "area": "all", "satellite": "goes-19", "maxAgeDays": 3
        });
        let normalized = normalize_policy_entry(old.as_object().unwrap());
        assert_eq!(normalized["satellites"], serde_json::json!(["goes-19"]));
        assert_eq!(
            normalized["maxAge"],
            serde_json::json!({ "value": 3, "unit": "days" })
        );
        assert!(
            !normalized.contains_key("enabled"),
            "the flag stays the caller's"
        );
        let broken = serde_json::json!({ "name": "A", "area": "all", "maxAgeDays": -3 });
        assert_eq!(
            normalize_policy_entry(broken.as_object().unwrap()),
            *broken.as_object().unwrap()
        );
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
