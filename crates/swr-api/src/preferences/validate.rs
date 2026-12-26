// SPDX-License-Identifier: GPL-3.0-or-later

//! The check of a preference document (ADR-044, decisions 2 and 4): the shape of
//! `docs/frontend/schemas/ui-preferences.schema.json` and the rules a schema cannot express, the
//! same ones `scripts/check-ui-schemas.py` applies. Unknown keys are refused, the document is
//! bounded, and the server does not know the widget catalogue: it checks the form of a `type` and
//! that `options` is a flat, bounded object.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

/// The schema version this build reads and writes.
pub(crate) const SCHEMA_VERSION: u64 = 1;
/// Most JSON bytes of a document.
pub(crate) const MAX_BYTES: usize = swr_storage::ui_preferences::MAX_JSON_BYTES;
/// Most problems reported at once.
const MAX_PROBLEMS: usize = 20;
/// Most widgets of one style, over all its pages.
const MAX_WIDGETS_PER_STYLE: usize = 48;

pub(crate) const STYLES: [&str; 4] = [
    "widgets-story",
    "clean-analytics",
    "mission-control",
    "signal-chain",
];
const THEMES: [&str; 3] = ["light", "dark", "system"];
const DENSITIES: [&str; 2] = ["comfortable", "compact"];
const VARIANTS: [&str; 5] = ["story", "analytics", "mission", "signal", "classic"];
const PRESETS: [&str; 3] = ["owner", "operator", "minimal"];
const RANGES: [&str; 5] = ["15m", "1h", "6h", "24h", "7d"];

/// One problem: where, and a stable code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Problem {
    pub(crate) path: String,
    pub(crate) code: &'static str,
}

struct Checker {
    problems: Vec<Problem>,
}

impl Checker {
    fn add(&mut self, path: &str, code: &'static str) {
        if self.problems.len() < MAX_PROBLEMS {
            self.problems.push(Problem {
                path: path.to_owned(),
                code,
            });
        }
    }

    fn object<'a>(&mut self, value: &'a Value, path: &str) -> Option<&'a Map<String, Value>> {
        let object = value.as_object();
        if object.is_none() {
            self.add(path, "wrong_type");
        }
        object
    }

    /// Reports every key of `map` not in `allowed`.
    fn only(&mut self, map: &Map<String, Value>, allowed: &[&str], path: &str) {
        for key in map.keys().filter(|key| !allowed.contains(&key.as_str())) {
            self.add(&format!("{path}.{key}"), "unknown_key");
        }
    }

    fn choice(&mut self, value: &Value, names: &[&str], nullable: bool, path: &str) {
        match value {
            Value::Null if nullable => {}
            Value::String(text) if names.contains(&text.as_str()) => {}
            Value::String(_) => self.add(path, "not_accepted"),
            _ => self.add(path, "wrong_type"),
        }
    }

    fn flag(&mut self, value: &Value, path: &str) {
        if !value.is_boolean() {
            self.add(path, "wrong_type");
        }
    }

    fn identifiers(&mut self, value: &Value, max: usize, path: &str) {
        match value {
            Value::Null => {}
            Value::Array(items) => {
                if items.len() > max {
                    self.add(path, "too_many");
                }
                let mut seen = BTreeSet::new();
                for (index, item) in items.iter().enumerate() {
                    let at = format!("{path}[{index}]");
                    match item.as_str() {
                        Some(text) if is_identifier(text, 40) => {
                            if !seen.insert(text) {
                                self.add(&at, "repeated");
                            }
                        }
                        Some(_) => self.add(&at, "pattern"),
                        None => self.add(&at, "wrong_type"),
                    }
                }
            }
            _ => self.add(path, "wrong_type"),
        }
    }

    fn menu(&mut self, value: &Value) {
        let Some(map) = self.object(value, "menu") else {
            return;
        };
        self.only(map, &["pins", "collapsed", "openGroups"], "menu");
        if let Some(pins) = map.get("pins") {
            self.identifiers(pins, 24, "menu.pins");
        }
        if let Some(collapsed) = map.get("collapsed") {
            self.flag(collapsed, "menu.collapsed");
        }
        if let Some(groups) = map.get("openGroups") {
            self.identifiers(groups, 16, "menu.openGroups");
        }
    }

    fn options(&mut self, value: &Value, path: &str) {
        let Some(map) = self.object(value, path) else {
            return;
        };
        if map.len() > 16 {
            self.add(path, "too_many");
        }
        for (key, item) in map {
            let at = format!("{path}.{key}");
            if !is_option_name(key) {
                self.add(&at, "pattern");
            }
            match item {
                Value::Null | Value::Bool(_) | Value::Number(_) => {}
                Value::String(text) => {
                    if text.chars().count() > 128 {
                        self.add(&at, "too_long");
                    }
                }
                Value::Array(items) => {
                    if items.len() > 16 {
                        self.add(&at, "too_many");
                    }
                    for entry in items {
                        match entry.as_str() {
                            Some(text) if text.chars().count() <= 64 => {}
                            Some(_) => self.add(&at, "too_long"),
                            None => self.add(&at, "wrong_type"),
                        }
                    }
                }
                Value::Object(_) => self.add(&at, "wrong_type"),
            }
        }
    }

    /// A widget; returns its identifier when valid.
    fn widget<'a>(&mut self, value: &'a Value, path: &str) -> Option<&'a str> {
        let map = self.object(value, path)?;
        self.only(map, &["id", "type", "version", "options"], path);
        for key in ["id", "type", "version"] {
            if !map.contains_key(key) {
                self.add(&format!("{path}.{key}"), "missing");
            }
        }
        let id = map.get("id").and_then(Value::as_str);
        if let Some(id) = map.get("id") {
            match id.as_str() {
                Some(text) if is_identifier(text, 32) => {}
                Some(_) => self.add(&format!("{path}.id"), "pattern"),
                None => self.add(&format!("{path}.id"), "wrong_type"),
            }
        }
        if let Some(kind) = map.get("type") {
            match kind.as_str() {
                Some(text) if is_identifier(text, 40) => {}
                Some(_) => self.add(&format!("{path}.type"), "pattern"),
                None => self.add(&format!("{path}.type"), "wrong_type"),
            }
        }
        if let Some(version) = map.get("version") {
            match version.as_u64() {
                Some(1..=999) => {}
                Some(_) => self.add(&format!("{path}.version"), "out_of_range"),
                None => self.add(&format!("{path}.version"), "wrong_type"),
            }
        }
        if let Some(options) = map.get("options") {
            self.options(options, &format!("{path}.options"));
        }
        id
    }

    fn grid(&mut self, value: &Value, device: &str, ids: &BTreeSet<&str>, path: &str) {
        let columns: i64 = match device {
            "pc" => 12,
            "tablet" => 6,
            _ => 1,
        };
        let items = match value {
            Value::Null => return,
            Value::Array(items) => items,
            _ => return self.add(path, "wrong_type"),
        };
        if items.len() > 48 {
            self.add(path, "too_many");
        }
        let mut taken: BTreeMap<(i64, i64), &str> = BTreeMap::new();
        let mut placed = BTreeSet::new();
        for (index, item) in items.iter().enumerate() {
            let at = format!("{path}[{index}]");
            let Some(map) = self.object(item, &at) else {
                continue;
            };
            self.only(map, &["id", "x", "y", "w", "h"], &at);
            let number = |key: &str| map.get(key).and_then(Value::as_i64);
            let (Some(id), Some(x), Some(y), Some(w), Some(h)) = (
                map.get("id").and_then(Value::as_str),
                number("x"),
                number("y"),
                number("w"),
                number("h"),
            ) else {
                self.add(&at, "missing_or_wrong_type");
                continue;
            };
            let in_range = is_identifier(id, 32)
                && (0..columns).contains(&x)
                && (0..=999).contains(&y)
                && (1..=columns).contains(&w)
                && (2..=12).contains(&h);
            if !in_range {
                self.add(&at, "out_of_range");
                continue;
            }
            if !ids.contains(id) {
                self.add(&at, "unknown_widget");
            }
            if !placed.insert(id) {
                self.add(&at, "placed_twice");
            }
            if x + w > columns {
                self.add(&at, "wider_than_the_grid");
            }
            let mut overlaps = false;
            for cell_x in x..x + w {
                for cell_y in y..y + h {
                    overlaps |= taken.insert((cell_x, cell_y), id).is_some();
                }
            }
            if overlaps {
                self.add(&at, "overlap");
            }
        }
    }

    /// A page; returns how many widgets it holds.
    fn page(&mut self, value: &Value, path: &str) -> usize {
        let Some(map) = self.object(value, path) else {
            return 0;
        };
        self.only(map, &["settings", "widgets", "grids"], path);
        for key in ["widgets", "grids"] {
            if !map.contains_key(key) {
                self.add(&format!("{path}.{key}"), "missing");
            }
        }
        if let Some(settings) = map.get("settings") {
            let at = format!("{path}.settings");
            if let Some(settings) = self.object(settings, &at) {
                self.only(settings, &["range", "compare", "syncZoom"], &at);
                if let Some(range) = settings.get("range") {
                    self.choice(range, &RANGES, false, &format!("{at}.range"));
                }
                for key in ["compare", "syncZoom"] {
                    if let Some(flag) = settings.get(key) {
                        self.flag(flag, &format!("{at}.{key}"));
                    }
                }
            }
        }
        let mut ids = BTreeSet::new();
        let mut count = 0;
        if let Some(widgets) = map.get("widgets") {
            let at = format!("{path}.widgets");
            if let Some(items) = widgets.as_array() {
                count = items.len();
                if count > 48 {
                    self.add(&at, "too_many");
                }
                for (index, item) in items.iter().enumerate() {
                    let widget_at = format!("{at}[{index}]");
                    if let Some(id) = self.widget(item, &widget_at)
                        && !ids.insert(id)
                    {
                        self.add(&widget_at, "repeated");
                    }
                }
            } else {
                self.add(&at, "wrong_type");
            }
        }
        if let Some(grids) = map.get("grids") {
            let at = format!("{path}.grids");
            if let Some(grids) = self.object(grids, &at) {
                self.only(grids, &["pc", "tablet", "phone"], &at);
                for (device, places) in grids {
                    if ["pc", "tablet", "phone"].contains(&device.as_str()) {
                        self.grid(places, device, &ids, &format!("{at}.{device}"));
                    }
                }
            }
        }
        count
    }

    fn dashboard(&mut self, value: &Value, path: &str) {
        let Some(map) = self.object(value, path) else {
            return;
        };
        self.only(map, &["preset", "pages"], path);
        if let Some(preset) = map.get("preset") {
            self.choice(preset, &PRESETS, true, &format!("{path}.preset"));
        }
        let Some(pages) = map.get("pages") else {
            return self.add(&format!("{path}.pages"), "missing");
        };
        let at = format!("{path}.pages");
        let Some(pages) = self.object(pages, &at) else {
            return;
        };
        if pages.len() > 8 {
            self.add(&at, "too_many");
        }
        let mut widgets = 0;
        for (name, page) in pages {
            let page_at = format!("{at}.{name}");
            if !is_identifier(name, 40) {
                self.add(&page_at, "pattern");
            }
            widgets += self.page(page, &page_at);
        }
        if widgets > MAX_WIDGETS_PER_STYLE {
            self.add(path, "too_many_widgets");
        }
    }
}

/// `^[a-z][a-z0-9-]{0,max-1}$`.
fn is_identifier(text: &str, max: usize) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && text.len() <= max
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// `^[a-z][A-Za-z0-9]{0,39}$`.
fn is_option_name(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && text.len() <= 40
        && chars.all(|c| c.is_ascii_alphanumeric())
}

/// Every problem of `document`; empty when it can be stored.
pub(crate) fn check(document: &Value) -> Vec<Problem> {
    let mut checker = Checker {
        problems: Vec::new(),
    };
    check_into(&mut checker, document);
    checker.problems
}

fn check_into(checker: &mut Checker, document: &Value) {
    let Some(map) = checker.object(document, "$") else {
        return;
    };
    if serde_json::to_vec(document).map_or(usize::MAX, |bytes| bytes.len()) > MAX_BYTES {
        checker.add("$", "too_large");
    }
    checker.only(
        map,
        &[
            "schemaVersion",
            "dashboardStyle",
            "theme",
            "density",
            "menuVariant",
            "menu",
            "dashboards",
        ],
        "$",
    );
    match map.get("schemaVersion") {
        Some(version) if version.as_u64() == Some(SCHEMA_VERSION) => {}
        Some(_) => checker.add("$.schemaVersion", "not_accepted"),
        None => checker.add("$.schemaVersion", "missing"),
    }
    for (key, names) in [
        ("dashboardStyle", &STYLES[..]),
        ("theme", &THEMES[..]),
        ("density", &DENSITIES[..]),
        ("menuVariant", &VARIANTS[..]),
    ] {
        if let Some(value) = map.get(key) {
            checker.choice(value, names, true, &format!("$.{key}"));
        }
    }
    if let Some(menu) = map.get("menu") {
        checker.menu(menu);
    }
    if let Some(dashboards) = map.get("dashboards")
        && let Some(dashboards) = checker.object(dashboards, "$.dashboards")
    {
        checker.only(dashboards, &STYLES, "$.dashboards");
        for style in STYLES {
            if let Some(dashboard) = dashboards.get(style) {
                checker.dashboard(dashboard, &format!("$.dashboards.{style}"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn example() -> Value {
        serde_json::from_str(include_str!(
            "../../../../docs/frontend/schemas/ui-preferences.example.json"
        ))
        .unwrap()
    }

    fn page(document: &mut Value) -> &mut Value {
        &mut document["dashboards"]["widgets-story"]["pages"]["main"]
    }

    #[test]
    fn the_example_of_the_schema_is_accepted() {
        assert_eq!(check(&example()), Vec::new());
        assert_eq!(check(&json!({"schemaVersion": 1})), Vec::new());
    }

    /// The invalid variations of `scripts/check-ui-schemas.py`, each refused.
    #[test]
    fn every_invalid_variation_of_the_schema_script_is_refused() {
        type Change = Box<dyn Fn(&mut Value)>;
        let changes: Vec<(&str, Change)> = vec![
            ("unknown key", Box::new(|d| d["color"] = json!("red"))),
            (
                "other schema version",
                Box::new(|d| d["schemaVersion"] = json!(2)),
            ),
            (
                "unknown style",
                Box::new(|d| d["dashboardStyle"] = json!("d")),
            ),
            (
                "unknown menu variant",
                Box::new(|d| d["menuVariant"] = json!("old")),
            ),
            (
                "repeated pin",
                Box::new(|d| d["menu"]["pins"] = json!(["logs", "logs"])),
            ),
            (
                "nested option",
                Box::new(|d| page(d)["widgets"][0]["options"] = json!({"a": {"b": 1}})),
            ),
            (
                "markup in a type",
                Box::new(|d| page(d)["widgets"][0]["type"] = json!("<b>")),
            ),
            (
                "height below the minimum",
                Box::new(|d| page(d)["grids"]["pc"][0]["h"] = json!(1)),
            ),
            (
                "wider than the grid",
                Box::new(|d| page(d)["grids"]["pc"][1]["x"] = json!(9)),
            ),
            (
                "overlap",
                Box::new(|d| page(d)["grids"]["pc"][1]["x"] = json!(7)),
            ),
            (
                "place without a widget",
                Box::new(|d| page(d)["grids"]["pc"][0]["id"] = json!("ghost")),
            ),
            (
                "repeated widget",
                Box::new(|d| {
                    let first = page(d)["widgets"][0].clone();
                    page(d)["widgets"].as_array_mut().unwrap().push(first);
                }),
            ),
            (
                "too many widgets",
                Box::new(|d| {
                    page(d)["widgets"] = Value::Array(
                        (0..49)
                            .map(|i| json!({"id": format!("w{i}"), "type": "gauge", "version": 1}))
                            .collect(),
                    );
                }),
            ),
            (
                "too large",
                Box::new(|d| {
                    let big: Map<String, Value> = (0..16)
                        .map(|i| (format!("o{i}"), json!(vec!["x".repeat(64); 16])))
                        .collect();
                    for widget in page(d)["widgets"].as_array_mut().unwrap() {
                        widget["options"] = Value::Object(big.clone());
                    }
                }),
            ),
        ];
        for (name, change) in changes {
            let mut document = example();
            change(&mut document);
            assert!(!check(&document).is_empty(), "accepted: {name}");
        }
    }

    #[test]
    fn a_null_choice_means_the_station_default_and_a_wrong_type_is_refused() {
        let ok = json!({"schemaVersion": 1, "dashboardStyle": null, "theme": null, "density": null, "menuVariant": null});
        assert_eq!(check(&ok), Vec::new());
        let bad = json!({"schemaVersion": 1, "theme": 3});
        assert_eq!(
            check(&bad),
            vec![Problem {
                path: "$.theme".into(),
                code: "wrong_type"
            }]
        );
        assert_eq!(check(&json!([])).len(), 1);
    }
}
