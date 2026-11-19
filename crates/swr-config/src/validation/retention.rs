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
    CRITERION_KEYS, MAX_POLICY_NAME_BYTES, RetentionAction, RetentionArea, RetentionCriterion,
    RetentionPolicy, Storage, is_identifier, is_product_type,
};

/// The keys an entry may have.
const ENTRY_KEYS: [&str; 10] = [
    "name",
    "enabled",
    "action",
    "area",
    "satellite",
    "productType",
    "rule",
    "maxAgeDays",
    "maxTotalMib",
    "maxFiles",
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
            Some(text) if RetentionAction::parse(text).is_some() => {}
            Some(text) if RetentionAction::RESERVED.contains(&text) => {
                report.push(ValidationIssue::error(at, code::NOT_IMPLEMENTED));
            }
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
    // Task 249: the derived versions of one rule of automatic enhanced products.
    selector(path, entry.get("rule"), "rule", is_identifier, "identifier", report);
    let present: Vec<&str> = CRITERION_KEYS
        .iter()
        .copied()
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
        if let (Some(value), Some((min, max))) = (entry.get(*key), RetentionCriterion::bounds(key))
        {
            // Zero and negative limits are outside the range.
            let _ = integer(&child(path, key), value, min, max, report);
        }
    }
    // The compaction acts on received images and is a matter of age (ADR-021 item 3).
    if entry.get("action").and_then(Value::as_str) == Some("compactLossless") {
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
        for key in present.iter().filter(|key| **key != "maxAgeDays") {
            report.push(
                ValidationIssue::error(child(path, key), code::NOT_ALLOWED_VALUE)
                    .with("allowed", ["maxAgeDays"].as_slice()),
            );
        }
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
            "b": { "name": "B", "area": "all", "maxAgeDays": -3, "action": "reduce" },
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
            ("storage.retentionPolicies.b.action", code::NOT_IMPLEMENTED),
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

    fn policy(enabled: bool) -> RetentionPolicy {
        RetentionPolicy {
            name: "p".to_owned(),
            enabled,
            action: RetentionAction::Delete,
            area: RetentionArea::Products,
            satellite: None,
            product_type: None,
            rule: None,
            criterion: RetentionCriterion::MaxFiles(10),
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
                criterion: RetentionCriterion::MaxAgeDays(9),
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
}
