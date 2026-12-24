// SPDX-License-Identifier: GPL-3.0-or-later

//! Rules of `images.watermark` (task 394, ADR-043): the shape and the limits of
//! `docs/operations/configuration.md`. A missing key takes its default. A scope other than `off` needs
//! what its mode draws: a text, a logo, or both.

use serde_json::{Map, Value};

use super::errors::{ValidationIssue, ValidationReport, code, wrong_type};
use super::sdr::{boolean, child, object};
use crate::descriptor::FieldDescriptor;
use crate::schema::{
    MAX_WATERMARK_TEXT_CHARS, MAX_WATERMARK_TEXT_LINES, MIN_WATERMARK_OPACITY, MIN_WATERMARK_SIDE,
    MIN_WATERMARK_TEXT_SIZE, WATERMARK_FIELDS, WATERMARK_FONTS, is_watermark_logo_name,
    watermark_colour, watermark_text_fields,
};

const SCOPES: [&str; 4] = ["off", "publicGallery", "exports", "all"];
const MODES: [&str; 3] = ["text", "textAndLogo", "logo"];
const ALIGNS: [&str; 3] = ["left", "center", "right"];
const POSITIONS: [&str; 4] = ["left", "right", "above", "below"];
const ANCHORS: [&str; 9] = [
    "topLeft",
    "top",
    "topRight",
    "left",
    "center",
    "right",
    "bottomLeft",
    "bottom",
    "bottomRight",
];

/// An object of the watermark and where it is.
struct Part<'a> {
    path: String,
    map: &'a Map<String, Value>,
}

impl<'a> Part<'a> {
    fn of(
        path: String,
        value: &'a Value,
        keys: &[&str],
        report: &mut ValidationReport,
    ) -> Option<Self> {
        object(&path, value, keys, report).map(|map| Self { path, map })
    }

    /// The object under `key`, when the document has it.
    fn part(&self, key: &str, keys: &[&str], report: &mut ValidationReport) -> Option<Self> {
        Self::of(child(&self.path, key), self.map.get(key)?, keys, report)
    }

    fn flag(&self, key: &str, report: &mut ValidationReport) {
        boolean(&child(&self.path, key), self.map.get(key), report);
    }

    fn number(&self, key: &str, min: f64, max: f64, report: &mut ValidationReport) {
        let Some(value) = self.map.get(key) else {
            return;
        };
        let path = child(&self.path, key);
        match value.as_f64() {
            None => report.push(wrong_type(&path, "number", value)),
            Some(number) if (min..=max).contains(&number) => {}
            Some(_) => report.push(
                ValidationIssue::error(path, code::OUT_OF_RANGE)
                    .with("minimum", min)
                    .with("maximum", max),
            ),
        }
    }

    /// The text under `key`; a value that is not a text is reported.
    fn text(&self, key: &str, report: &mut ValidationReport) -> Option<&'a str> {
        let value = self.map.get(key)?;
        if value.as_str().is_none() {
            report.push(wrong_type(&child(&self.path, key), "string", value));
        }
        value.as_str()
    }

    fn choice(&self, key: &str, allowed: &[&str], report: &mut ValidationReport) {
        if let Some(text) = self.text(key, report)
            && !allowed.contains(&text)
        {
            report.push(
                ValidationIssue::error(child(&self.path, key), code::NOT_ALLOWED_VALUE)
                    .with("allowed", allowed.to_vec()),
            );
        }
    }

    fn colour(&self, report: &mut ValidationReport) {
        if let Some(text) = self.text("colour", report)
            && watermark_colour(text).is_none()
        {
            report.push(
                ValidationIssue::error(child(&self.path, "colour"), code::INVALID_FORMAT)
                    .with("format", "colour"),
            );
        }
    }
}

/// `images.watermark`.
pub(crate) fn check_watermark(
    field: &FieldDescriptor,
    value: &Value,
    report: &mut ValidationReport,
) {
    let keys = [
        "scope",
        "mode",
        "text",
        "shadow",
        "logo",
        "placement",
        "repeat",
    ];
    let Some(mark) = Part::of(field.key.to_owned(), value, &keys, report) else {
        return;
    };
    mark.choice("scope", &SCOPES, report);
    mark.choice("mode", &MODES, report);
    let keys = [
        "content", "font", "bold", "size", "colour", "opacity", "align", "wrap", "outline",
    ];
    if let Some(text) = mark.part("text", &keys, report) {
        check_text(&text, report);
    }
    let keys = ["enabled", "offsetX", "offsetY", "blur", "colour", "opacity"];
    if let Some(shadow) = mark.part("shadow", &keys, report) {
        shadow.flag("enabled", report);
        shadow.number("offsetX", -1.0, 1.0, report);
        shadow.number("offsetY", -1.0, 1.0, report);
        shadow.number("blur", 0.0, 1.0, report);
        shadow.colour(report);
        shadow.number("opacity", 0.0, 1.0, report);
    }
    let keys = ["file", "scale", "opacity", "position", "spacing"];
    if let Some(logo) = mark.part("logo", &keys, report) {
        if let Some(file) = logo.text("file", report)
            && !file.is_empty()
            && !is_watermark_logo_name(file)
        {
            report.push(
                ValidationIssue::error(child(&logo.path, "file"), code::INVALID_FORMAT)
                    .with("format", "watermark_logo"),
            );
        }
        logo.number("scale", 0.25, 10.0, report);
        logo.number("opacity", MIN_WATERMARK_OPACITY, 1.0, report);
        logo.choice("position", &POSITIONS, report);
        logo.number("spacing", 0.0, 4.0, report);
    }
    let keys = ["x", "y", "width", "height", "anchor", "margin"];
    if let Some(place) = mark.part("placement", &keys, report) {
        place.number("x", 0.0, 1.0, report);
        place.number("y", 0.0, 1.0, report);
        place.number("width", MIN_WATERMARK_SIDE, 1.0, report);
        place.number("height", MIN_WATERMARK_SIDE, 1.0, report);
        place.choice("anchor", &ANCHORS, report);
        place.number("margin", 0.0, 0.25, report);
    }
    if let Some(repeat) = mark.part("repeat", &["enabled", "gap"], report) {
        repeat.flag("enabled", report);
        repeat.number("gap", 0.0, 1.0, report);
    }
    check_complete(&mark, report);
}

fn check_text(text: &Part<'_>, report: &mut ValidationReport) {
    if let Some(content) = text.text("content", report) {
        let path = child(&text.path, "content");
        if content.chars().count() > MAX_WATERMARK_TEXT_CHARS {
            report.push(
                ValidationIssue::error(path, code::TOO_LONG)
                    .with("maxLength", MAX_WATERMARK_TEXT_CHARS),
            );
        } else if content.lines().count() > MAX_WATERMARK_TEXT_LINES {
            report.push(
                ValidationIssue::error(path, code::TOO_MANY_ITEMS)
                    .with("maxItems", MAX_WATERMARK_TEXT_LINES),
            );
        } else if content.chars().any(|c| c.is_control() && c != '\n') {
            report.push(
                ValidationIssue::error(path, code::INVALID_FORMAT).with("format", "watermark_text"),
            );
        } else {
            match watermark_text_fields(content) {
                None => report.push(
                    ValidationIssue::error(path, code::INVALID_FORMAT)
                        .with("format", "watermark_text"),
                ),
                Some(names) if names.iter().any(|n| !WATERMARK_FIELDS.contains(n)) => report.push(
                    ValidationIssue::error(path, code::NOT_ALLOWED_VALUE)
                        .with("allowed", WATERMARK_FIELDS.to_vec()),
                ),
                Some(_) => {}
            }
        }
    }
    text.choice("font", &WATERMARK_FONTS, report);
    text.flag("bold", report);
    if text.map.get("size").and_then(Value::as_f64) != Some(0.0) {
        text.number("size", MIN_WATERMARK_TEXT_SIZE, 0.5, report);
    }
    text.colour(report);
    text.number("opacity", MIN_WATERMARK_OPACITY, 1.0, report);
    text.choice("align", &ALIGNS, report);
    text.flag("wrap", report);
    if let Some(outline) = text.part("outline", &["enabled", "width", "colour"], report) {
        outline.flag("enabled", report);
        outline.number("width", 0.0, 0.3, report);
        outline.colour(report);
    }
}

/// A watermark that is on has something to draw.
fn check_complete(mark: &Part<'_>, report: &mut ValidationReport) {
    let named = |key: &str, default| mark.map.get(key).map_or(Some(default), Value::as_str);
    if named("scope", "off") == Some("off") {
        return;
    }
    let mode = named("mode", "text");
    let empty = |part: &str, key: &str| {
        mark.map
            .get(part)
            .and_then(|value| value.get(key))
            .is_none_or(|value| value.as_str().is_some_and(|text| text.trim().is_empty()))
    };
    if mode != Some("logo") && empty("text", "content") {
        let path = child(&child(&mark.path, "text"), "content");
        report.push(ValidationIssue::error(path, code::REQUIRED));
    }
    if mode != Some("text") && empty("logo", "file") {
        let path = child(&child(&mark.path, "logo"), "file");
        report.push(ValidationIssue::error(path, code::REQUIRED));
    }
}
