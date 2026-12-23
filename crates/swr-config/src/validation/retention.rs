// SPDX-License-Identifier: GPL-3.0-or-later

//! Rules of `storage.retentionPolicies` (task 171): the key of each entry is a policy identifier;
//! each entry has a name, an area, an action that exists in this version, optional selectors and
//! exactly one criterion with a positive limit. The `compactLossless` action (task 223) applies to
//! the products area and only by age. Two policies that select the same files with the
//! same kind of criterion contradict each other and are refused (cross-field rule). The rule that a
//! policy is created disabled and enabled only after its preview needs the document in force, so it
//! is a separate function the save path of the interface calls: [`enabling_issues`].

use std::collections::BTreeMap;

use serde_json::Value;

use super::errors::{ValidationIssue, ValidationReport, code, wrong_type};
use super::sdr::{boolean, child, integer, object, required};
use crate::descriptor::FieldDescriptor;
use crate::schema::{
    CRITERION_KEYS, LEGACY_AGE_KEY, MAX_POLICY_NAME_BYTES, MAX_POLICY_SELECTORS,
    MAX_RETENTION_AGE_DAYS, MAX_RETENTION_AGE_MINUTES, MAX_RETENTION_SCHEDULE_MINUTES,
    MIN_REDUCE_AGE_DAYS, MIN_RETENTION_AGE_MINUTES, MIN_RETENTION_SCHEDULE_MINUTES, Period,
    PeriodUnit, REDUCE_DIVISORS, REDUCE_QUALITY_RANGE, RetentionAction, RetentionArea,
    RetentionCriterion, RetentionPolicy, RetentionStatus, Storage, is_identifier, is_product_type,
};

/// The keys an entry may have (`satellite`, `productType` and `maxAgeDays` are the shape before
/// task 257, still read).
const ENTRY_KEYS: [&str; 18] = [
    "name",
    "enabled",
    "action",
    "scaleDivisor",
    "encoding",
    "quality",
    "area",
    "satellite",
    "satellites",
    "productType",
    "productTypes",
    "statuses",
    "rule",
    "maxAge",
    "maxAgeDays",
    "maxTotalMib",
    "maxFiles",
    "schedule",
];

/// `storage.retentionPolicies`.
pub(crate) fn check_policies(
    field: &FieldDescriptor,
    value: &Value,
    report: &mut ValidationReport,
) {
    let Value::Object(map) = value else {
        report.push(wrong_type(field.key, "object", value));
        return;
    };
    if let Some(max) = field.max_items.filter(|max| map.len() > *max) {
        report.push(ValidationIssue::error(field.key, code::TOO_MANY_ITEMS).with("maxItems", max));
        return;
    }
    for (id, entry) in map {
        let path = child(field.key, id);
        if !is_identifier(id) {
            report.push(
                ValidationIssue::error(path.clone(), code::INVALID_FORMAT)
                    .with("format", "identifier"),
            );
        }
        check_entry(&path, entry, report);
    }
}

/// One policy, at `path`.
#[allow(clippy::too_many_lines)] // one entry, its fields checked in the order of the file
pub(crate) fn check_entry(path: &str, value: &Value, report: &mut ValidationReport) {
    let Some(entry) = object(path, value, &ENTRY_KEYS, report) else {
        return;
    };
    if let Some(name) = required(path, entry, "name", "string", report) {
        let at = child(path, "name");
        match name.as_str() {
            None => report.push(wrong_type(&at, "string", name)),
            Some(text) if text.len() > MAX_POLICY_NAME_BYTES => report.push(
                ValidationIssue::error(at, code::TOO_LONG).with("maxLength", MAX_POLICY_NAME_BYTES),
            ),
            Some(text) if text.trim().is_empty() || text.chars().any(char::is_control) => {
                report
                    .push(ValidationIssue::error(at, code::INVALID_FORMAT).with("format", "name"));
            }
            Some(_) => {}
        }
    }
    boolean(&child(path, "enabled"), entry.get("enabled"), report);
    if let Some(action) = entry.get("action") {
        let at = child(path, "action");
        match action.as_str() {
            None => report.push(wrong_type(&at, "string", action)),
            Some(text) if RetentionAction::parse(text).is_some() || text == "reduce" => {}
            Some(_) => report.push(
                ValidationIssue::error(at, code::NOT_ALLOWED_VALUE)
                    .with("allowed", RetentionAction::NAMES.as_slice()),
            ),
        }
    }
    if let Some(area) = required(path, entry, "area", "string", report) {
        let at = child(path, "area");
        match area.as_str() {
            None => report.push(wrong_type(&at, "string", area)),
            Some(text) if RetentionArea::parse(text).is_some() => {}
            Some(_) => report.push(
                ValidationIssue::error(at, code::NOT_ALLOWED_VALUE)
                    .with("allowed", RetentionArea::NAMES.as_slice()),
            ),
        }
    }
    selector(
        path,
        entry.get("satellite"),
        "satellite",
        is_identifier,
        "identifier",
        report,
    );
    selector(
        path,
        entry.get("productType"),
        "productType",
        is_product_type,
        "product_type",
        report,
    );
    // Task 257: the selectors are sets; the single selectors above are the shape before it.
    selector_list(
        path,
        entry,
        ("satellites", "satellite"),
        is_identifier,
        "identifier",
        report,
    );
    selector_list(
        path,
        entry,
        ("productTypes", "productType"),
        is_product_type,
        "product_type",
        report,
    );
    check_statuses(path, entry.get("statuses"), report);
    // Task 249: the derived versions of one rule of automatic enhanced products.
    selector(
        path,
        entry.get("rule"),
        "rule",
        is_identifier,
        "identifier",
        report,
    );
    let present: Vec<&str> = CRITERION_KEYS
        .iter()
        .copied()
        .chain([LEGACY_AGE_KEY])
        .filter(|key| entry.contains_key(*key))
        .collect();
    if present.len() != 1 {
        // None or several: the policy must say exactly what it keeps.
        report.push(
            ValidationIssue::error(child(path, "criterion"), code::REQUIRED)
                .with("when", "exactly_one_criterion")
                .with("allowed", CRITERION_KEYS.as_slice()),
        );
    }
    for key in &present {
        let Some(value) = entry.get(*key) else {
            continue;
        };
        match *key {
            "maxAge" => check_period(
                &child(path, key),
                value,
                "value",
                (MIN_RETENTION_AGE_MINUTES, MAX_RETENTION_AGE_MINUTES),
                Period::is_valid_age,
                report,
            ),
            LEGACY_AGE_KEY => {
                let _ = integer(&child(path, key), value, 1, MAX_RETENTION_AGE_DAYS, report);
            }
            _ => {
                if let Some((min, max)) = RetentionCriterion::bounds(key) {
                    // Zero and negative limits are outside the range.
                    let _ = integer(&child(path, key), value, min, max, report);
                }
            }
        }
    }
    if let Some(schedule) = entry.get("schedule")
        && !schedule.is_null()
    {
        check_period(
            &child(path, "schedule"),
            schedule,
            "every",
            (
                MIN_RETENTION_SCHEDULE_MINUTES,
                MAX_RETENTION_SCHEDULE_MINUTES,
            ),
            Period::is_valid_schedule,
            report,
        );
    }
    check_reduce_parameters(path, entry, report);
    // The compaction and the reduction act on received images and are a matter of age
    // (ADR-021 items 3 and 4).
    if matches!(
        entry.get("action").and_then(Value::as_str),
        Some("compactLossless" | "reduce")
    ) {
        if entry
            .get("area")
            .and_then(Value::as_str)
            .is_some_and(|area| area != "products")
        {
            report.push(
                ValidationIssue::error(child(path, "area"), code::NOT_ALLOWED_VALUE)
                    .with("allowed", ["products"].as_slice()),
            );
        }
        for key in present
            .iter()
            .filter(|key| !matches!(**key, "maxAge" | LEGACY_AGE_KEY))
        {
            report.push(
                ValidationIssue::error(child(path, key), code::NOT_ALLOWED_VALUE)
                    .with("allowed", ["maxAge"].as_slice()),
            );
        }
        if !entry
            .get("statuses")
            .and_then(Value::as_array)
            .is_none_or(Vec::is_empty)
        {
            // A compaction acts on the pixels of an image; the status is a matter of deletion.
            report.push(
                ValidationIssue::error(child(path, "statuses"), code::NOT_ALLOWED_VALUE)
                    .with("allowed", Vec::<String>::new()),
            );
        }
    }
}

/// The parameters of the `reduce` action (task 224): present and valid for it, absent for any other
/// action; the age is at least [`MIN_REDUCE_AGE_DAYS`] days.
fn check_reduce_parameters(
    path: &str,
    entry: &serde_json::Map<String, Value>,
    report: &mut ValidationReport,
) {
    let keys = ["scaleDivisor", "encoding", "quality"];
    if entry.get("action").and_then(Value::as_str) != Some("reduce") {
        for key in keys.iter().filter(|key| entry.contains_key(**key)) {
            report.push(
                ValidationIssue::error(child(path, key), code::NOT_ALLOWED_VALUE)
                    .with("allowed", Vec::<String>::new()),
            );
        }
        return;
    }
    let divisor = match entry.get("scaleDivisor") {
        None => {
            report.push(ValidationIssue::error(
                child(path, "scaleDivisor"),
                code::REQUIRED,
            ));
            None
        }
        Some(value) => match value.as_u64().and_then(|n| u8::try_from(n).ok()) {
            Some(n) if REDUCE_DIVISORS.contains(&n) => Some(n),
            _ => {
                report.push(
                    ValidationIssue::error(child(path, "scaleDivisor"), code::NOT_ALLOWED_VALUE)
                        .with("allowed", REDUCE_DIVISORS.as_slice()),
                );
                None
            }
        },
    };
    let encoding = match entry.get("encoding").map(Value::as_str) {
        None => {
            report.push(ValidationIssue::error(
                child(path, "encoding"),
                code::REQUIRED,
            ));
            None
        }
        Some(Some(text @ ("jpeg" | "webpLossless"))) => Some(text),
        Some(_) => {
            report.push(
                ValidationIssue::error(child(path, "encoding"), code::NOT_ALLOWED_VALUE)
                    .with("allowed", ["jpeg", "webpLossless"].as_slice()),
            );
            None
        }
    };
    match (encoding, entry.get("quality")) {
        (Some("jpeg"), None) => {
            report.push(ValidationIssue::error(
                child(path, "quality"),
                code::REQUIRED,
            ));
        }
        (Some("jpeg"), Some(value)) => {
            let _ = integer(
                &child(path, "quality"),
                value,
                u64::from(REDUCE_QUALITY_RANGE.0),
                u64::from(REDUCE_QUALITY_RANGE.1),
                report,
            );
        }
        (Some("webpLossless"), Some(_)) => {
            report.push(
                ValidationIssue::error(child(path, "quality"), code::NOT_ALLOWED_VALUE)
                    .with("allowed", Vec::<String>::new()),
            );
        }
        _ => {}
    }
    // A divisor of 1 with the lossless encoding changes nothing but the container: that is the
    // lossless compaction (task 223).
    if divisor == Some(1) && encoding == Some("webpLossless") {
        report.push(
            ValidationIssue::error(child(path, "encoding"), code::NOT_ALLOWED_VALUE)
                .with("allowed", ["jpeg"].as_slice()),
        );
    }
    // The least age: what is reduced is at least a week old.
    let at = child(path, "maxAge");
    if let Some(period) = entry.get("maxAge").and_then(|value| {
        Some(Period::new(
            value.get("value")?.as_u64()?,
            PeriodUnit::parse(value.get("unit")?.as_str()?)?,
        ))
    }) && period.minutes() < MIN_REDUCE_AGE_DAYS * 1_440
    {
        report.push(
            ValidationIssue::error(at, code::OUT_OF_RANGE)
                .with("minimumMinutes", MIN_REDUCE_AGE_DAYS * 1_440),
        );
    }
    if entry
        .get(LEGACY_AGE_KEY)
        .and_then(Value::as_u64)
        .is_some_and(|days| days < MIN_REDUCE_AGE_DAYS)
    {
        report.push(
            ValidationIssue::error(child(path, LEGACY_AGE_KEY), code::OUT_OF_RANGE)
                .with("minimumMinutes", MIN_REDUCE_AGE_DAYS * 1_440),
        );
    }
}

/// `{ "<count_key>": n, "unit": name }` at `path`, with its length in minutes inside `limits`.
fn check_period(
    path: &str,
    value: &Value,
    count_key: &str,
    limits: (u64, u64),
    valid: fn(Period) -> bool,
    report: &mut ValidationReport,
) {
    let allowed = [count_key, "unit"];
    let Some(map) = object(path, value, &allowed, report) else {
        return;
    };
    let count = required(path, map, count_key, "integer", report)
        .and_then(|count| integer(&child(path, count_key), count, 1, u64::MAX >> 1, report));
    let unit = required(path, map, "unit", "string", report).and_then(|unit| {
        let at = child(path, "unit");
        match unit.as_str() {
            None => {
                report.push(wrong_type(&at, "string", unit));
                None
            }
            Some(text) => {
                let parsed = PeriodUnit::parse(text);
                if parsed.is_none() {
                    report.push(
                        ValidationIssue::error(at, code::NOT_ALLOWED_VALUE)
                            .with("allowed", PeriodUnit::NAMES.as_slice()),
                    );
                }
                parsed
            }
        }
    });
    if let (Some(count), Some(unit)) = (count, unit)
        && !valid(Period::new(count, unit))
    {
        report.push(
            ValidationIssue::error(path, code::OUT_OF_RANGE)
                .with("minimumMinutes", limits.0)
                .with("maximumMinutes", limits.1),
        );
    }
}

/// `statuses`: a list of the names a policy can select.
fn check_statuses(path: &str, value: Option<&Value>, report: &mut ValidationReport) {
    let at = child(path, "statuses");
    match value {
        None | Some(Value::Null) => {}
        Some(Value::Array(items)) => {
            if items.len() > RetentionStatus::NAMES.len() {
                report.push(
                    ValidationIssue::error(at.clone(), code::TOO_MANY_ITEMS)
                        .with("maxItems", RetentionStatus::NAMES.len()),
                );
            }
            for item in items {
                match item.as_str() {
                    None => report.push(wrong_type(&at, "string", item)),
                    Some(text) if RetentionStatus::parse(text).is_some() => {}
                    Some(_) => report.push(
                        ValidationIssue::error(at.clone(), code::NOT_ALLOWED_VALUE)
                            .with("allowed", RetentionStatus::NAMES.as_slice()),
                    ),
                }
            }
        }
        Some(other) => report.push(wrong_type(&at, "array", other)),
    }
}

/// A selector set (`satellites`, `productTypes`): a bounded list of valid texts, not mixed with
/// the single selector of the shape before task 257.
fn selector_list(
    path: &str,
    entry: &serde_json::Map<String, Value>,
    (key, single): (&str, &str),
    valid: fn(&str) -> bool,
    format: &str,
    report: &mut ValidationReport,
) {
    let at = child(path, key);
    match entry.get(key) {
        None | Some(Value::Null) => return,
        Some(Value::Array(items)) => {
            if items.len() > MAX_POLICY_SELECTORS {
                report.push(
                    ValidationIssue::error(at.clone(), code::TOO_MANY_ITEMS)
                        .with("maxItems", MAX_POLICY_SELECTORS),
                );
            }
            for item in items {
                match item {
                    Value::String(text) if valid(text) => {}
                    Value::String(_) => report.push(
                        ValidationIssue::error(at.clone(), code::INVALID_FORMAT)
                            .with("format", format),
                    ),
                    other => report.push(wrong_type(&at, "string", other)),
                }
            }
        }
        Some(other) => report.push(wrong_type(&at, "array", other)),
    }
    if entry.get(single).is_some_and(|value| !value.is_null()) {
        report.push(ValidationIssue::error(at, code::DUPLICATE_ENTRY).with("other", single));
    }
}

fn selector(
    path: &str,
    value: Option<&Value>,
    key: &str,
    valid: fn(&str) -> bool,
    format: &str,
    report: &mut ValidationReport,
) {
    match value {
        None | Some(Value::Null) => {}
        Some(Value::String(text)) if valid(text) => {}
        Some(Value::String(_)) => report.push(
            ValidationIssue::error(child(path, key), code::INVALID_FORMAT).with("format", format),
        ),
        Some(other) => report.push(wrong_type(&child(path, key), "string", other)),
    }
}

/// Cross-field rule: two policies that select the same files (area and selectors) with the same
/// action and the same kind of criterion contradict each other. The later one (in identifier
/// order) is reported, naming the first.
pub(crate) fn check_contradictions(
    policies: &BTreeMap<String, RetentionPolicy>,
    report: &mut ValidationReport,
) {
    let list: Vec<(&String, &RetentionPolicy)> = policies.iter().collect();
    for (index, (id, policy)) in list.iter().enumerate() {
        if let Some((first, _)) = list[..index]
            .iter()
            .find(|(_, other)| other.contradicts(policy))
        {
            report.push(
                ValidationIssue::error(
                    format!("storage.retentionPolicies.{id}"),
                    code::RETENTION_CONFLICT,
                )
                .with("policy", first.as_str()),
            );
        }
    }
}

/// The issues of a candidate `storage.retentionPolicies` against the policies in force: a policy
/// that does not exist yet must be created disabled, and a disabled policy cannot be enabled by
/// saving the document; enabling is the command that follows the preview
/// (`docs/operations/retention.md`). A value that is not an object of objects reports nothing here
/// (the validation reports its shape).
#[must_use]
pub fn enabling_issues(current: &Storage, candidate: Option<&Value>) -> Vec<ValidationIssue> {
    let Some(Value::Object(map)) = candidate else {
        return Vec::new();
    };
    map.iter()
        .filter(|(_, entry)| entry.get("enabled") == Some(&Value::Bool(true)))
        .filter(|(id, _)| {
            !current
                .retention_policies
                .get(id.as_str())
                .is_some_and(|policy| policy.enabled)
        })
        .map(|(id, _)| {
            ValidationIssue::error(
                format!("storage.retentionPolicies.{id}.enabled"),
                code::RETENTION_ENABLE_REQUIRES_PREVIEW,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::descriptor::field;

    fn issues(value: &Value) -> Vec<(String, &'static str)> {
        let mut report = ValidationReport::default();
        check_policies(
            &field("storage.retentionPolicies").unwrap(),
            value,
            &mut report,
        );
        report.errors().map(|i| (i.path.clone(), i.code)).collect()
    }

    #[test]
    fn a_complete_policy_is_valid() {
        let value = serde_json::json!({
            "old": { "name": "Old", "enabled": false, "action": "delete", "area": "products",
                     "satellite": "goes-19", "productType": "image", "maxAgeDays": 30 },
            "cap": { "name": "Cap", "area": "all", "satellite": null, "maxTotalMib": 1 }
        });
        assert_eq!(issues(&value), Vec::new());
    }

    #[test]
    fn unknown_targets_and_limits_out_of_range_are_refused() {
        let value = serde_json::json!({
            "Bad Id": { "name": "", "area": "everything", "maxFiles": 0, "unknown": 1 },
            "b": { "name": "B", "area": "all", "maxAgeDays": -3, "action": "shred" },
            "c": { "name": "C", "area": "all", "maxFiles": 1, "maxAgeDays": 1 },
            "d": { "name": "D", "area": "all" },
            "e": { "name": "E", "area": "all", "maxTotalMib": 1.5, "action": "shred",
                   "satellite": "GOES 19", "productType": "../x", "enabled": "yes" }
        });
        let found = issues(&value);
        let expected = [
            ("storage.retentionPolicies.Bad Id", code::INVALID_FORMAT),
            (
                "storage.retentionPolicies.Bad Id.unknown",
                code::UNKNOWN_KEY,
            ),
            (
                "storage.retentionPolicies.Bad Id.name",
                code::INVALID_FORMAT,
            ),
            (
                "storage.retentionPolicies.Bad Id.area",
                code::NOT_ALLOWED_VALUE,
            ),
            (
                "storage.retentionPolicies.Bad Id.maxFiles",
                code::OUT_OF_RANGE,
            ),
            ("storage.retentionPolicies.b.maxAgeDays", code::OUT_OF_RANGE),
            (
                "storage.retentionPolicies.b.action",
                code::NOT_ALLOWED_VALUE,
            ),
            ("storage.retentionPolicies.c.criterion", code::REQUIRED),
            ("storage.retentionPolicies.d.criterion", code::REQUIRED),
            (
                "storage.retentionPolicies.e.maxTotalMib",
                code::INVALID_TYPE,
            ),
            (
                "storage.retentionPolicies.e.action",
                code::NOT_ALLOWED_VALUE,
            ),
            (
                "storage.retentionPolicies.e.satellite",
                code::INVALID_FORMAT,
            ),
            (
                "storage.retentionPolicies.e.productType",
                code::INVALID_FORMAT,
            ),
            ("storage.retentionPolicies.e.enabled", code::INVALID_TYPE),
        ];
        for (path, code) in expected {
            assert!(
                found.iter().any(|(p, c)| p == path && *c == code),
                "{path} {code} in {found:?}"
            );
        }
        assert_eq!(found.len(), expected.len(), "{found:?}");
    }

    #[test]
    fn the_compaction_is_by_age_on_the_products_area_only() {
        let ok = serde_json::json!({
            "c": { "name": "C", "action": "compactLossless", "area": "products",
                   "productType": "image-abi", "maxAgeDays": 30 }
        });
        assert_eq!(issues(&ok), Vec::new());
        let bad = serde_json::json!({
            "a": { "name": "A", "action": "compactLossless", "area": "derived", "maxAgeDays": 30 },
            "b": { "name": "B", "action": "compactLossless", "area": "products", "maxFiles": 30 },
            "c": { "name": "C", "action": "compactLossless", "area": "all", "maxTotalMib": 30 },
            "d": { "name": "D", "action": "compactLossless", "area": "products", "maxAgeDays": 0 }
        });
        let found = issues(&bad);
        for (path, issue) in [
            ("storage.retentionPolicies.a.area", code::NOT_ALLOWED_VALUE),
            (
                "storage.retentionPolicies.b.maxFiles",
                code::NOT_ALLOWED_VALUE,
            ),
            ("storage.retentionPolicies.c.area", code::NOT_ALLOWED_VALUE),
            (
                "storage.retentionPolicies.c.maxTotalMib",
                code::NOT_ALLOWED_VALUE,
            ),
            ("storage.retentionPolicies.d.maxAgeDays", code::OUT_OF_RANGE),
        ] {
            assert!(
                found.iter().any(|(p, c)| p == path && *c == issue),
                "{path} {issue} in {found:?}"
            );
        }
        assert_eq!(found.len(), 5, "{found:?}");
    }

    #[test]
    fn the_policies_are_bounded() {
        let many: serde_json::Map<String, Value> = (0..=crate::schema::MAX_RETENTION_POLICIES)
            .map(|i| (format!("p{i}"), serde_json::json!({})))
            .collect();
        assert_eq!(
            issues(&Value::Object(many)),
            [("storage.retentionPolicies".to_owned(), code::TOO_MANY_ITEMS)]
        );
        assert_eq!(
            issues(&serde_json::json!([])),
            [("storage.retentionPolicies".to_owned(), code::INVALID_TYPE)]
        );
    }

    #[test]
    fn the_new_shape_is_valid_and_its_bounds_are_checked() {
        let ok = serde_json::json!({
            "a": { "name": "A", "area": "products", "satellites": ["goes-18", "goes-19"],
                   "productTypes": ["emwin-text", "unhandled-dcs"], "statuses": ["incomplete"],
                   "maxAge": { "value": 12, "unit": "hours" },
                   "schedule": { "every": 1, "unit": "hours" } },
            "b": { "name": "B", "area": "all", "satellites": [], "productTypes": [],
                   "maxAge": { "value": 5, "unit": "minutes" },
                   "schedule": { "every": 52, "unit": "weeks" } }
        });
        assert_eq!(issues(&ok), Vec::new());
        let bad = serde_json::json!({
            "a": { "name": "A", "area": "all", "maxAge": { "value": 4, "unit": "minutes" } },
            "b": { "name": "B", "area": "all", "maxAge": { "value": 5300, "unit": "weeks" } },
            "c": { "name": "C", "area": "all", "maxAge": { "value": 1, "unit": "years" } },
            "d": { "name": "D", "area": "all", "maxAge": { "unit": "days" } },
            "e": { "name": "E", "area": "all", "maxFiles": 1,
                   "schedule": { "every": 4, "unit": "minutes" } },
            "f": { "name": "F", "area": "all", "maxFiles": 1,
                   "schedule": { "every": 53, "unit": "weeks" } },
            "g": { "name": "G", "area": "all", "maxFiles": 1, "statuses": ["lost"],
                   "satellites": "goes-19", "productTypes": ["../x"] },
            "h": { "name": "H", "area": "all", "maxFiles": 1, "satellite": "a", "satellites": ["a"] },
            "i": { "name": "I", "area": "all", "maxAge": { "value": 1, "unit": "days" }, "maxAgeDays": 1 }
        });
        let found = issues(&bad);
        for (path, issue) in [
            ("storage.retentionPolicies.a.maxAge", code::OUT_OF_RANGE),
            ("storage.retentionPolicies.b.maxAge", code::OUT_OF_RANGE),
            (
                "storage.retentionPolicies.c.maxAge.unit",
                code::NOT_ALLOWED_VALUE,
            ),
            (
                "storage.retentionPolicies.d.maxAge.value",
                code::INVALID_TYPE,
            ),
            ("storage.retentionPolicies.e.schedule", code::OUT_OF_RANGE),
            ("storage.retentionPolicies.f.schedule", code::OUT_OF_RANGE),
            (
                "storage.retentionPolicies.g.statuses",
                code::NOT_ALLOWED_VALUE,
            ),
            ("storage.retentionPolicies.g.satellites", code::INVALID_TYPE),
            (
                "storage.retentionPolicies.g.productTypes",
                code::INVALID_FORMAT,
            ),
            (
                "storage.retentionPolicies.h.satellites",
                code::DUPLICATE_ENTRY,
            ),
            ("storage.retentionPolicies.i.criterion", code::REQUIRED),
        ] {
            assert!(
                found.iter().any(|(p, c)| p == path && *c == issue),
                "{path} {issue} in {found:?}"
            );
        }
        assert_eq!(found.len(), 11, "{found:?}");
    }

    #[test]
    fn the_selector_sets_are_bounded() {
        let many: Vec<String> = (0..=MAX_POLICY_SELECTORS)
            .map(|i| format!("s{i}"))
            .collect();
        let value = serde_json::json!({
            "a": { "name": "A", "area": "all", "maxFiles": 1, "satellites": many }
        });
        assert_eq!(
            issues(&value),
            [(
                "storage.retentionPolicies.a.satellites".to_owned(),
                code::TOO_MANY_ITEMS
            )]
        );
    }

    #[test]
    fn a_compaction_selects_no_status() {
        let value = serde_json::json!({
            "c": { "name": "C", "action": "compactLossless", "area": "products",
                   "statuses": ["incomplete"], "maxAge": { "value": 2, "unit": "weeks" } }
        });
        assert_eq!(
            issues(&value),
            [(
                "storage.retentionPolicies.c.statuses".to_owned(),
                code::NOT_ALLOWED_VALUE
            )]
        );
    }

    fn policy(enabled: bool) -> RetentionPolicy {
        RetentionPolicy {
            name: "p".to_owned(),
            enabled,
            action: RetentionAction::Delete,
            area: RetentionArea::Products,
            satellites: Vec::new(),
            product_types: Vec::new(),
            statuses: Vec::new(),
            rule: None,
            criterion: RetentionCriterion::MaxFiles(10),
            schedule: None,
        }
    }

    #[test]
    fn contradictory_policies_are_refused() {
        let mut policies = BTreeMap::new();
        policies.insert("a".to_owned(), policy(false));
        policies.insert(
            "b".to_owned(),
            RetentionPolicy {
                criterion: RetentionCriterion::MaxFiles(99),
                ..policy(false)
            },
        );
        policies.insert(
            "c".to_owned(),
            RetentionPolicy {
                criterion: RetentionCriterion::days(9),
                ..policy(false)
            },
        );
        let mut report = ValidationReport::default();
        check_contradictions(&policies, &mut report);
        let found: Vec<_> = report.errors().map(|i| (i.path.clone(), i.code)).collect();
        assert_eq!(
            found,
            [(
                "storage.retentionPolicies.b".to_owned(),
                code::RETENTION_CONFLICT
            )]
        );
        assert_eq!(report.errors().next().unwrap().params["policy"], "a");
    }

    #[test]
    fn a_policy_is_created_disabled_and_not_enabled_by_saving() {
        let mut current = Storage::default();
        current
            .retention_policies
            .insert("on".to_owned(), policy(true));
        current
            .retention_policies
            .insert("off".to_owned(), policy(false));
        let candidate = serde_json::json!({
            "on": { "enabled": true },
            "off": { "enabled": true },
            "new": { "enabled": true },
            "quiet": { "enabled": false }
        });
        let paths: Vec<String> = enabling_issues(&current, Some(&candidate))
            .into_iter()
            .map(|issue| issue.path)
            .collect();
        assert_eq!(
            paths,
            [
                "storage.retentionPolicies.new.enabled",
                "storage.retentionPolicies.off.enabled"
            ]
        );
        assert_eq!(enabling_issues(&current, None), Vec::new());
        assert_eq!(
            enabling_issues(&current, Some(&serde_json::json!(3))),
            Vec::new()
        );
    }

    fn reduce(extra: &serde_json::Value) -> serde_json::Value {
        let mut entry = serde_json::json!({
            "name": "R", "action": "reduce", "area": "products",
            "maxAge": { "value": 90, "unit": "days" },
            "scaleDivisor": 2, "encoding": "jpeg", "quality": 85
        });
        if let (Some(map), Some(more)) = (entry.as_object_mut(), extra.as_object()) {
            for (key, value) in more {
                if value.is_null() {
                    map.remove(key);
                } else {
                    map.insert(key.clone(), value.clone());
                }
            }
        }
        serde_json::json!({ "r": entry })
    }

    #[test]
    fn a_reduction_with_valid_parameters_is_accepted_and_typed() {
        assert_eq!(issues(&reduce(&serde_json::json!({}))), Vec::new());
        assert_eq!(
            issues(&reduce(
                &serde_json::json!({ "encoding": "webpLossless", "quality": null })
            )),
            Vec::new()
        );
        assert_eq!(
            issues(&reduce(
                &serde_json::json!({ "scaleDivisor": 1, "quality": 60 })
            )),
            Vec::new()
        );
        let policies = crate::schema::policies_from_value(&reduce(&serde_json::json!({}))).unwrap();
        assert_eq!(
            policies["r"].action,
            RetentionAction::Reduce(crate::schema::ReduceParams {
                scale_divisor: 2,
                encoding: crate::schema::ReduceEncoding::Jpeg(85)
            })
        );
        assert!(!policies["r"].enabled);
    }

    #[test]
    fn a_reduction_is_refused_for_a_young_age_a_bad_combination_or_a_bad_parameter() {
        let at = |value: serde_json::Value| issues(&reduce(&value));
        // Younger than 7 days.
        assert_eq!(
            at(serde_json::json!({ "maxAge": { "value": 6, "unit": "days" } })),
            [(
                "storage.retentionPolicies.r.maxAge".to_owned(),
                code::OUT_OF_RANGE
            )]
        );
        assert_eq!(
            at(serde_json::json!({ "maxAge": { "value": 167, "unit": "hours" } })),
            [(
                "storage.retentionPolicies.r.maxAge".to_owned(),
                code::OUT_OF_RANGE
            )]
        );
        assert_eq!(
            at(serde_json::json!({ "maxAge": { "value": 1, "unit": "weeks" } })),
            Vec::new()
        );
        // Divisor 1 with the lossless encoding is the compaction.
        assert_eq!(
            at(
                serde_json::json!({ "scaleDivisor": 1, "encoding": "webpLossless", "quality": null })
            ),
            [(
                "storage.retentionPolicies.r.encoding".to_owned(),
                code::NOT_ALLOWED_VALUE
            )]
        );
        // Quality out of 60 to 95, a divisor that is not 1, 2 or 4, an unknown encoding.
        for quality in [59, 96, 0] {
            assert_eq!(
                at(serde_json::json!({ "quality": quality })),
                [(
                    "storage.retentionPolicies.r.quality".to_owned(),
                    code::OUT_OF_RANGE
                )],
                "{quality}"
            );
        }
        assert_eq!(
            at(serde_json::json!({ "scaleDivisor": 3 })),
            [(
                "storage.retentionPolicies.r.scaleDivisor".to_owned(),
                code::NOT_ALLOWED_VALUE
            )]
        );
        assert_eq!(
            at(serde_json::json!({ "encoding": "png" })),
            [(
                "storage.retentionPolicies.r.encoding".to_owned(),
                code::NOT_ALLOWED_VALUE
            )]
        );
        // Required parameters; a quality with the lossless encoding; other areas and criteria.
        assert_eq!(
            at(serde_json::json!({ "scaleDivisor": null })),
            [(
                "storage.retentionPolicies.r.scaleDivisor".to_owned(),
                code::REQUIRED
            )]
        );
        assert_eq!(
            at(serde_json::json!({ "quality": null })),
            [(
                "storage.retentionPolicies.r.quality".to_owned(),
                code::REQUIRED
            )]
        );
        assert_eq!(
            at(serde_json::json!({ "encoding": "webpLossless" })),
            [(
                "storage.retentionPolicies.r.quality".to_owned(),
                code::NOT_ALLOWED_VALUE
            )]
        );
        assert_eq!(
            at(serde_json::json!({ "area": "derived" })),
            [(
                "storage.retentionPolicies.r.area".to_owned(),
                code::NOT_ALLOWED_VALUE
            )]
        );
        // The parameters belong to the reduction only.
        let other = serde_json::json!({ "d": { "name": "D", "area": "all", "maxFiles": 3,
                                              "scaleDivisor": 2 } });
        assert_eq!(
            issues(&other),
            [(
                "storage.retentionPolicies.d.scaleDivisor".to_owned(),
                code::NOT_ALLOWED_VALUE
            )]
        );
    }
}
