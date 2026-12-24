// SPDX-License-Identifier: GPL-3.0-or-later

//! Rules of `images.publicGallery` (task 274, ADR-036): an object with the keys `enabled`
//! (boolean), `title` (at most 80 characters, no control character), `products` (at most 128
//! selectors `rule:<id>`, `channel:<id>` or `title:<text>`, without repetition), `maxAgeDays` (1 to
//! 365) and `showStationLocation` (boolean). A missing key takes its default.

use serde_json::Value;

use super::errors::{ValidationIssue, ValidationReport, code, wrong_type};
use super::sdr::{boolean, child, integer, object};
use crate::descriptor::FieldDescriptor;
use crate::schema::{
    MAX_PUBLIC_GALLERY_MAX_AGE_DAYS, MAX_PUBLIC_GALLERY_PRODUCTS,
    MAX_PUBLIC_GALLERY_SELECTOR_BYTES, MAX_PUBLIC_GALLERY_TITLE_CHARS,
    MIN_PUBLIC_GALLERY_MAX_AGE_DAYS, PublicSelector,
};

/// The keys the object may have.
const KEYS: [&str; 5] = [
    "enabled",
    "title",
    "products",
    "maxAgeDays",
    "showStationLocation",
];

/// `images.publicGallery`.
pub(crate) fn check_public_gallery(
    field: &FieldDescriptor,
    value: &Value,
    report: &mut ValidationReport,
) {
    let path = field.key;
    let Some(entry) = object(path, value, &KEYS, report) else {
        return;
    };
    boolean(&child(path, "enabled"), entry.get("enabled"), report);
    boolean(
        &child(path, "showStationLocation"),
        entry.get("showStationLocation"),
        report,
    );
    if let Some(days) = entry.get("maxAgeDays") {
        integer(
            &child(path, "maxAgeDays"),
            days,
            u64::from(MIN_PUBLIC_GALLERY_MAX_AGE_DAYS),
            u64::from(MAX_PUBLIC_GALLERY_MAX_AGE_DAYS),
            report,
        );
    }
    if let Some(title) = entry.get("title") {
        check_title(&child(path, "title"), title, report);
    }
    if let Some(products) = entry.get("products") {
        check_products(&child(path, "products"), products, report);
    }
}

fn check_title(path: &str, value: &Value, report: &mut ValidationReport) {
    match value.as_str() {
        None => report.push(wrong_type(path, "string", value)),
        Some(text) if text.chars().count() > MAX_PUBLIC_GALLERY_TITLE_CHARS => report.push(
            ValidationIssue::error(path, code::TOO_LONG)
                .with("maxLength", MAX_PUBLIC_GALLERY_TITLE_CHARS),
        ),
        Some(text) if text.chars().any(char::is_control) => {
            report.push(ValidationIssue::error(path, code::INVALID_FORMAT).with("format", "name"));
        }
        Some(_) => {}
    }
}

fn check_products(path: &str, value: &Value, report: &mut ValidationReport) {
    let Value::Array(items) = value else {
        report.push(wrong_type(path, "array", value));
        return;
    };
    if items.len() > MAX_PUBLIC_GALLERY_PRODUCTS {
        report.push(
            ValidationIssue::error(path, code::TOO_MANY_ITEMS)
                .with("maxItems", MAX_PUBLIC_GALLERY_PRODUCTS),
        );
        return;
    }
    let mut seen: Vec<&str> = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let at = format!("{path}[{index}]");
        let Some(text) = item.as_str() else {
            report.push(wrong_type(&at, "string", item));
            continue;
        };
        if text.len() > MAX_PUBLIC_GALLERY_SELECTOR_BYTES {
            report.push(
                ValidationIssue::error(at, code::TOO_LONG)
                    .with("maxLength", MAX_PUBLIC_GALLERY_SELECTOR_BYTES),
            );
        } else if PublicSelector::parse(text).is_none() {
            report.push(
                ValidationIssue::error(at, code::INVALID_FORMAT).with("format", "public_selector"),
            );
        } else if seen.contains(&text) {
            report.push(ValidationIssue::error(at, code::DUPLICATE_ENTRY));
        } else {
            seen.push(text);
        }
    }
}
