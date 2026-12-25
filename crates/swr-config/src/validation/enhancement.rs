// SPDX-License-Identifier: GPL-3.0-or-later

//! Rules of `images.enhancementRules` (task 249): the key of each entry is a rule identifier; each
//! entry has a name, a kind, a recipe of a known type, optional selector lists, an optional overlay
//! and the wait of a rule of several channels. Only the shape is checked here: whether the
//! operations of a chain and the built-in recipes exist is the Image Manager's check (see
//! `schema::enhancement`).

use serde_json::{Map, Value};

use super::errors::{ValidationIssue, ValidationReport, code, wrong_type};
use super::sdr::{boolean, child, integer, object, range, required};
use crate::descriptor::FieldDescriptor;
use crate::schema::{
    MAX_RECIPE_ID_BYTES, MAX_RULE_ANIMATION_FRAME_MS, MAX_RULE_ANIMATION_FRAMES,
    MAX_RULE_NEIGHBOUR_MINUTES,
    MAX_RULE_NAME_BYTES, MAX_RULE_STEPS, MAX_RULE_WAIT_MINUTES, MAX_SELECTOR_BYTES,
    MAX_SELECTOR_VALUES, MIN_RULE_ANIMATION_FRAME_MS, MIN_RULE_ANIMATION_FRAMES,
    MIN_RULE_WAIT_MINUTES, OVERLAY_COLOURS, OVERLAY_KEYS, RULE_KEYS, RuleKind, RuleRecipe,
    is_identifier,
};

/// `images.enhancementRules`.
pub(crate) fn check_rules(field: &FieldDescriptor, value: &Value, report: &mut ValidationReport) {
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

fn text(at: &str, value: &Value, max: usize, report: &mut ValidationReport) {
    match value.as_str() {
        None => report.push(wrong_type(at, "string", value)),
        Some(text) if text.len() > max => {
            report.push(ValidationIssue::error(at, code::TOO_LONG).with("maxLength", max));
        }
        Some(text) if text.trim().is_empty() || text.chars().any(char::is_control) => {
            report.push(ValidationIssue::error(at, code::INVALID_FORMAT).with("format", "name"));
        }
        Some(_) => {}
    }
}

/// A selector value: letters, digits, `.`, `_` and `-`, at most [`MAX_SELECTOR_BYTES`].
fn is_selector(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_SELECTOR_BYTES
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn selector_list(path: &str, key: &str, value: Option<&Value>, report: &mut ValidationReport) {
    let at = child(path, key);
    let items = match value {
        None | Some(Value::Null) => return,
        Some(Value::Array(items)) => items,
        Some(other) => {
            report.push(wrong_type(&at, "array", other));
            return;
        }
    };
    if items.len() > MAX_SELECTOR_VALUES {
        report.push(
            ValidationIssue::error(at.clone(), code::TOO_MANY_ITEMS)
                .with("maxItems", MAX_SELECTOR_VALUES),
        );
        return;
    }
    for (index, item) in items.iter().enumerate() {
        let item_at = format!("{at}[{index}]");
        match item.as_str() {
            None => report.push(wrong_type(&item_at, "string", item)),
            Some(text) if is_selector(text) => {}
            Some(_) => report.push(
                ValidationIssue::error(item_at, code::INVALID_FORMAT).with("format", "selector"),
            ),
        }
    }
}

fn check_recipe(path: &str, value: &Value, report: &mut ValidationReport) {
    let Some(recipe) = object(path, value, &["type", "steps", "example"], report) else {
        return;
    };
    let Some(kind) = required(path, recipe, "type", "string", report) else {
        return;
    };
    let at = child(path, "type");
    match kind.as_str() {
        None => report.push(wrong_type(&at, "string", kind)),
        Some("chain") => {
            if recipe.contains_key("example") {
                report.push(ValidationIssue::error(
                    child(path, "example"),
                    code::UNKNOWN_KEY,
                ));
            }
            if let Some(steps) = required(path, recipe, "steps", "array", report) {
                let steps_at = child(path, "steps");
                match steps.as_array() {
                    None => report.push(wrong_type(&steps_at, "array", steps)),
                    Some(items) if items.is_empty() => report.push(
                        ValidationIssue::error(steps_at, code::REQUIRED).with("when", "a_step"),
                    ),
                    Some(items) if items.len() > MAX_RULE_STEPS => report.push(
                        ValidationIssue::error(steps_at, code::TOO_MANY_ITEMS)
                            .with("maxItems", MAX_RULE_STEPS),
                    ),
                    Some(items) => {
                        for (index, step) in items.iter().enumerate() {
                            let entry_at = format!("{steps_at}[{index}]");
                            if let Some(map) =
                                object(&entry_at, step, &["id", "version", "parameters"], report)
                                && let Some(id) = required(&entry_at, map, "id", "string", report)
                                && !id.is_string()
                            {
                                report.push(wrong_type(&child(&entry_at, "id"), "string", id));
                            }
                        }
                    }
                }
            }
        }
        Some("composition" | "composite") => {
            if recipe.contains_key("steps") {
                report.push(ValidationIssue::error(
                    child(path, "steps"),
                    code::UNKNOWN_KEY,
                ));
            }
            if let Some(example) = required(path, recipe, "example", "string", report) {
                text(
                    &child(path, "example"),
                    example,
                    MAX_RECIPE_ID_BYTES,
                    report,
                );
            }
        }
        Some(_) => report.push(
            ValidationIssue::error(at, code::NOT_ALLOWED_VALUE)
                .with("allowed", RuleRecipe::TYPES.as_slice()),
        ),
    }
}

fn check_overlay(path: &str, value: &Value, report: &mut ValidationReport) {
    if value.is_null() {
        return;
    }
    let Some(overlay) = object(path, value, &OVERLAY_KEYS, report) else {
        return;
    };
    for key in ["borders", "states", "grid"] {
        boolean(&child(path, key), overlay.get(key), report);
    }
    if let Some(colour) = overlay.get("colour") {
        let at = child(path, "colour");
        match colour.as_str() {
            None => report.push(wrong_type(&at, "string", colour)),
            Some(name) if OVERLAY_COLOURS.contains(&name) => {}
            Some(_) => report.push(
                ValidationIssue::error(at, code::NOT_ALLOWED_VALUE)
                    .with("allowed", OVERLAY_COLOURS.as_slice()),
            ),
        }
    }
}

/// One rule, at `path`.
pub(crate) fn check_entry(path: &str, value: &Value, report: &mut ValidationReport) {
    let Some(entry) = object(path, value, &RULE_KEYS, report) else {
        return;
    };
    if let Some(name) = required(path, entry, "name", "string", report) {
        text(&child(path, "name"), name, MAX_RULE_NAME_BYTES, report);
    }
    if let Some(description) = entry.get("description").filter(|d| !d.is_null()) {
        let at = child(path, "description");
        match description.as_str() {
            None => report.push(wrong_type(&at, "string", description)),
            Some(text) if text.len() > 200 => {
                report.push(ValidationIssue::error(at, code::TOO_LONG).with("maxLength", 200));
            }
            Some(_) => {}
        }
    }
    boolean(&child(path, "enabled"), entry.get("enabled"), report);
    boolean(&child(path, "legend"), entry.get("legend"), report);
    if let Some(kind) = required(path, entry, "kind", "string", report) {
        let at = child(path, "kind");
        match kind.as_str() {
            None => report.push(wrong_type(&at, "string", kind)),
            Some(name) if RuleKind::parse(name).is_some() => {}
            Some(_) => report.push(
                ValidationIssue::error(at, code::NOT_ALLOWED_VALUE)
                    .with("allowed", RuleKind::NAMES.as_slice()),
            ),
        }
    }
    for key in ["satellites", "regions", "channels", "products"] {
        selector_list(path, key, entry.get(key), report);
    }
    if let Some(recipe) = required(path, entry, "recipe", "object", report) {
        check_recipe(&child(path, "recipe"), recipe, report);
    }
    if let Some(overlay) = entry.get("overlay") {
        check_overlay(&child(path, "overlay"), overlay, report);
    }
    if let Some(wait) = entry.get("waitMinutes") {
        let _ = integer(
            &child(path, "waitMinutes"),
            wait,
            u64::from(MIN_RULE_WAIT_MINUTES),
            u64::from(MAX_RULE_WAIT_MINUTES),
            report,
        );
    }
    if let Some(minutes) = entry.get("neighbourMinutes").filter(|v| !v.is_null()) {
        let _ = integer(
            &child(path, "neighbourMinutes"),
            minutes,
            0,
            u64::from(MAX_RULE_NEIGHBOUR_MINUTES),
            report,
        );
    }
    check_animation(path, entry, report);
}

/// Task 392: `animationFrames` is `0` (none) or from 2 to 48; `animationFrameMs` from 100 to 2000.
fn check_animation(path: &str, entry: &Map<String, Value>, report: &mut ValidationReport) {
    if let Some(frames) = entry.get("animationFrames").filter(|v| !v.is_null()) {
        let at = child(path, "animationFrames");
        let max = u64::from(MAX_RULE_ANIMATION_FRAMES);
        if integer(&at, frames, 0, max, report) == Some(1) {
            report.push(range(&at, u64::from(MIN_RULE_ANIMATION_FRAMES), max));
        }
    }
    if let Some(ms) = entry.get("animationFrameMs").filter(|v| !v.is_null()) {
        let _ = integer(
            &child(path, "animationFrameMs"),
            ms,
            u64::from(MIN_RULE_ANIMATION_FRAME_MS),
            u64::from(MAX_RULE_ANIMATION_FRAME_MS),
            report,
        );
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::descriptor::field;

    fn issues(value: &Value) -> Vec<(String, &'static str)> {
        let mut report = ValidationReport::default();
        check_rules(
            &field("images.enhancementRules").unwrap(),
            value,
            &mut report,
        );
        report
            .issues()
            .iter()
            .map(|issue| (issue.path.clone(), issue.code))
            .collect()
    }

    #[test]
    fn the_default_rules_are_valid() {
        let rules = serde_json::to_value(crate::schema::default_rules()).unwrap();
        assert_eq!(issues(&rules), Vec::new());
    }

    #[test]
    fn invalid_rules_are_refused_with_their_reasons() {
        let found = issues(&json!({
            "Bad Id": {"name": "", "kind": "other", "unknown": 1,
                "recipe": {"type": "chain", "steps": []}},
            "b": {"name": "B", "kind": "enhanced", "satellites": "goes-19",
                "regions": ["F D"], "recipe": {"type": "magic"}, "waitMinutes": 0,
                "overlay": {"colour": "red", "borders": 1}},
            "c": {"name": "C", "kind": "false-colour", "recipe": {"type": "composition"}},
            "d": {"name": "D", "kind": "enhanced"},
            "e": {"name": "E", "kind": "enhanced",
                "recipe": {"type": "chain", "steps": [{"parameters": {}}]}}
        }));
        let expected: Vec<(String, &str)> = [
            ("images.enhancementRules.Bad Id", code::INVALID_FORMAT),
            ("images.enhancementRules.Bad Id.unknown", code::UNKNOWN_KEY),
            ("images.enhancementRules.Bad Id.name", code::INVALID_FORMAT),
            (
                "images.enhancementRules.Bad Id.kind",
                code::NOT_ALLOWED_VALUE,
            ),
            (
                "images.enhancementRules.Bad Id.recipe.steps",
                code::REQUIRED,
            ),
            ("images.enhancementRules.b.satellites", code::INVALID_TYPE),
            ("images.enhancementRules.b.regions[0]", code::INVALID_FORMAT),
            (
                "images.enhancementRules.b.recipe.type",
                code::NOT_ALLOWED_VALUE,
            ),
            (
                "images.enhancementRules.b.overlay.borders",
                code::INVALID_TYPE,
            ),
            (
                "images.enhancementRules.b.overlay.colour",
                code::NOT_ALLOWED_VALUE,
            ),
            ("images.enhancementRules.b.waitMinutes", code::OUT_OF_RANGE),
            (
                "images.enhancementRules.c.recipe.example",
                code::INVALID_TYPE,
            ),
            ("images.enhancementRules.d.recipe", code::INVALID_TYPE),
            (
                "images.enhancementRules.e.recipe.steps[0].id",
                code::INVALID_TYPE,
            ),
        ]
        .into_iter()
        .map(|(f, c)| (f.to_owned(), c))
        .collect();
        assert_eq!(found, expected);
    }

    #[test]
    fn the_animation_of_a_rule_is_none_or_from_two_to_forty_eight_frames() {
        let rule = |extra: Value| {
            let mut rule = json!({"name": "A", "kind": "enhanced",
                "recipe": {"type": "chain", "steps": [{"id": "invert"}]}});
            rule.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            json!({ "a": rule })
        };
        for good in [
            json!({}),
            json!({"animationFrames": 0}),
            json!({"neighbourMinutes": 0}),
            json!({"neighbourMinutes": 15}),
            json!({"animationFrames": 2, "animationFrameMs": 100}),
            json!({"animationFrames": 48, "animationFrameMs": 2000}),
        ] {
            assert_eq!(issues(&rule(good)), Vec::new());
        }
        for (bad, field) in [
            (json!({"animationFrames": 1}), "animationFrames"),
            (json!({"neighbourMinutes": 16}), "neighbourMinutes"),
            (json!({"animationFrames": 49}), "animationFrames"),
            (
                json!({"animationFrames": 4, "animationFrameMs": 99}),
                "animationFrameMs",
            ),
            (
                json!({"animationFrames": 4, "animationFrameMs": 2001}),
                "animationFrameMs",
            ),
        ] {
            assert_eq!(
                issues(&rule(bad)),
                vec![(
                    format!("images.enhancementRules.a.{field}"),
                    code::OUT_OF_RANGE
                )]
            );
        }
        let wrong = issues(&rule(json!({"animationFrames": "4"})));
        assert_eq!(wrong[0].1, code::INVALID_TYPE);
    }

    #[test]
    fn too_many_rules_or_selector_values_are_refused() {
        let rule = json!({"name": "A", "kind": "enhanced",
            "recipe": {"type": "chain", "steps": [{"id": "invert"}]}});
        let many: serde_json::Map<String, Value> = (0..=crate::schema::MAX_ENHANCEMENT_RULES)
            .map(|n| (format!("r{n}"), rule.clone()))
            .collect();
        assert_eq!(
            issues(&Value::Object(many)),
            [("images.enhancementRules".to_owned(), code::TOO_MANY_ITEMS)]
        );
        let channels: Vec<String> = (0..=MAX_SELECTOR_VALUES).map(|n| n.to_string()).collect();
        let mut wide = rule;
        wide["channels"] = json!(channels);
        assert_eq!(
            issues(&json!({ "a": wide })),
            [(
                "images.enhancementRules.a.channels".to_owned(),
                code::TOO_MANY_ITEMS
            )]
        );
    }
}
