// SPDX-License-Identifier: GPL-3.0-or-later

//! Field rules, driven by the descriptors: the type, the limits and the format of each option
//! are the same values the interface shows. Also builds the typed document once it is valid.

use std::net::IpAddr;
use std::path::PathBuf;

use serde_json::{Map, Value};
use swr_core::{Cidr, LimitError, Parameter, ParameterKind, ProfileOverrides};

use super::errors::{ValidationIssue, ValidationReport, code, wrong_type};
use crate::descriptor::{FieldDescriptor, FieldKind};
use crate::loader::valid_host;
use crate::schema::{
    Alerts, Antenna, General, Images, Interface, InterfaceLanguage, LogLevel, MAX_FREQUENCY_HZ,
    MIN_FREQUENCY_HZ, Monitoring, Network, Pipelines, Plugins, Processing, Satellites, Sdr,
    Settings, Storage, is_identifier, split_override_key,
};
use crate::schema::{Database, DatabaseBackend, HttpsMode, Security, TlsMode};

/// Checks every option present in the document. A missing option is valid (its default applies).
pub(crate) fn check(
    document: &Map<String, Value>,
    fields: &[FieldDescriptor],
    report: &mut ValidationReport,
) {
    for field in fields {
        if let Some(value) = lookup(document, field.key) {
            check_field(field, value, report);
        }
    }
    check_bulletin_lists(document, report);
}

/// The lists of the bulletin retention (task 212): at most their entries, each of at most
/// [`MAX_BULLETIN_ENTRY_CHARS`] characters and none with a space inside. A list the field rules
/// already refused (not a string, too long) is not checked again.
fn check_bulletin_lists(document: &Map<String, Value>, report: &mut ValidationReport) {
    for (key, max_entries) in [
        (
            "storage.bulletinFollow",
            crate::schema::MAX_BULLETIN_FOLLOW_ENTRIES,
        ),
        (
            "storage.bulletinDropClasses",
            crate::schema::MAX_BULLETIN_DROP_ENTRIES,
        ),
    ] {
        let Some(text) = lookup(document, key).and_then(Value::as_str) else {
            continue;
        };
        let entries = crate::schema::bulletin_entries(text);
        if entries.len() > max_entries {
            report.push(
                ValidationIssue::error(key, code::TOO_MANY_ITEMS).with("maxItems", max_entries),
            );
        } else if entries.iter().any(|entry| {
            entry.chars().count() > crate::schema::MAX_BULLETIN_ENTRY_CHARS
                || entry.chars().any(char::is_whitespace)
        }) {
            report.push(
                ValidationIssue::error(key, code::INVALID_FORMAT).with("format", "bulletin_list"),
            );
        }
    }
}

fn lookup<'a>(document: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    let (section, option) = key.split_once('.')?;
    document.get(section)?.as_object()?.get(option)
}

fn check_field(field: &FieldDescriptor, value: &Value, report: &mut ValidationReport) {
    let path = field.key;
    match field.kind {
        FieldKind::Boolean => {
            if !value.is_boolean() {
                report.push(wrong_type(path, "boolean", value));
            }
        }
        FieldKind::Integer => check_integer(field, value, report),
        FieldKind::Path => match value.as_str() {
            Some(text) => check_path(field, text, report),
            None => report.push(wrong_type(path, "string", value)),
        },
        FieldKind::Text => match value.as_str() {
            Some(text) if field.max_length.is_some_and(|max| text.len() > max) => report.push(
                ValidationIssue::error(path, code::TOO_LONG).with("maxLength", field.max_length),
            ),
            Some(text) if text.chars().any(char::is_control) => report
                .push(ValidationIssue::error(path, code::INVALID_FORMAT).with("format", "text")),
            Some(_) => {}
            None => report.push(wrong_type(path, "string", value)),
        },
        FieldKind::Enumeration { values } => match value.as_str() {
            Some(text) if values.iter().any(|v| v.eq_ignore_ascii_case(text)) => {}
            Some(_) => report.push(
                ValidationIssue::error(path, code::NOT_ALLOWED_VALUE).with("allowed", values),
            ),
            None => report.push(wrong_type(path, "string", value)),
        },
        FieldKind::IpAddress => match value.as_str() {
            Some(text) if text.parse::<IpAddr>().is_ok() => {}
            Some(_) => report.push(
                ValidationIssue::error(path, code::INVALID_FORMAT).with("format", "ip_address"),
            ),
            None => report.push(wrong_type(path, "string", value)),
        },
        FieldKind::NetworkList => check_list(field, value, report, |_, text| {
            text.parse::<Cidr>()
                .is_ok()
                .then_some(())
                .ok_or(("cidr", None))
        }),
        FieldKind::HostNameList => check_list(field, value, report, |field, text| {
            if field.max_length.is_some_and(|max| text.len() > max) {
                Err(("host_name", field.max_length))
            } else if valid_host(text) {
                Ok(())
            } else {
                Err(("host_name", None))
            }
        }),
        FieldKind::ProfileOverrides => check_overrides(path, value, report),
        FieldKind::SatelliteSelection => check_selection(field, value, report),
        FieldKind::SatelliteFrequencyOverrides => check_frequency_overrides(field, value, report),
        FieldKind::SdrDevices => super::sdr::check_devices(field, value, report),
        FieldKind::SdrPlaybackFiles => super::sdr::check_playback_files(field, value, report),
        FieldKind::SdrRemoteSources => super::remote_sources::check(field, value, report),
        FieldKind::PipelineInstances => super::pipelines::check_instances(field, value, report),
        FieldKind::RetentionPolicies => super::retention::check_policies(field, value, report),
        FieldKind::EnhancementRules => super::enhancement::check_rules(field, value, report),
        FieldKind::QualityHistory => {
            super::monitoring::check_quality_history(field, value, report);
        }
        FieldKind::MetricsHistory => {
            super::monitoring::check_metrics_history(field, value, report);
        }
        FieldKind::AlertRules => super::alerts::check_rules(field, value, report),
        FieldKind::AlertNoise => super::alerts::check_noise(field, value, report),
        FieldKind::AlertChannels => super::alerts::check_channels(field, value, report),
        FieldKind::PublicGallery => {
            super::public_gallery::check_public_gallery(field, value, report);
        }
        FieldKind::Watermark => super::watermark::check_watermark(field, value, report),
        FieldKind::Station => super::antenna::check_station(field, value, report),
        FieldKind::AntennaUnit => super::antenna_unit::check_antenna_unit(field, value, report),
        FieldKind::Pointing => super::pointing::check_pointing(field, value, report),
        FieldKind::OrbitalData => super::orbital::check_orbital_data(field, value, report),
    }
}

/// An object of at most `max_items` entries; `None` (after reporting) when it is not one.
fn bounded_object<'a>(
    field: &FieldDescriptor,
    value: &'a Value,
    report: &mut ValidationReport,
) -> Option<&'a Map<String, Value>> {
    let Value::Object(map) = value else {
        report.push(wrong_type(field.key, "object", value));
        return None;
    };
    if let Some(max) = field.max_items.filter(|max| map.len() > *max) {
        report.push(ValidationIssue::error(field.key, code::TOO_MANY_ITEMS).with("maxItems", max));
        return None;
    }
    Some(map)
}

fn entry_path(field: &FieldDescriptor, key: &str) -> String {
    format!(
        "{}.{}",
        field.key,
        key.chars().take(MAX_KEY_CHARS).collect::<String>()
    )
}

/// Satellite selection: pipeline identifier to profile identifier, both valid identifiers.
fn check_selection(field: &FieldDescriptor, value: &Value, report: &mut ValidationReport) {
    let Some(map) = bounded_object(field, value, report) else {
        return;
    };
    for (key, value) in map {
        let entry = entry_path(field, key);
        if !is_identifier(key) {
            report.push(
                ValidationIssue::error(entry.clone(), code::INVALID_FORMAT)
                    .with("format", "identifier"),
            );
        }
        match value.as_str() {
            Some(text) if is_identifier(text) => {}
            Some(_) => report.push(
                ValidationIssue::error(entry, code::INVALID_FORMAT).with("format", "identifier"),
            ),
            None => report.push(wrong_type(&entry, "string", value)),
        }
    }
}

/// Frequency overrides: `<profile id>/<transmission id>` to a frequency in hertz inside the
/// limits.
fn check_frequency_overrides(
    field: &FieldDescriptor,
    value: &Value,
    report: &mut ValidationReport,
) {
    let Some(map) = bounded_object(field, value, report) else {
        return;
    };
    for (key, value) in map {
        let entry = entry_path(field, key);
        if split_override_key(key).is_none() {
            report.push(
                ValidationIssue::error(entry.clone(), code::INVALID_FORMAT)
                    .with("format", "profile_and_transmission"),
            );
        }
        match value {
            Value::Number(number) => match number.as_u64() {
                Some(hz) if (MIN_FREQUENCY_HZ..=MAX_FREQUENCY_HZ).contains(&hz) => {}
                Some(_) => report.push(frequency_range(&entry)),
                None if number.is_i64() => report.push(frequency_range(&entry)),
                None => report.push(wrong_type(&entry, "integer", value)),
            },
            _ => report.push(wrong_type(&entry, "integer", value)),
        }
    }
}

fn frequency_range(path: &str) -> ValidationIssue {
    ValidationIssue::error(path, code::OUT_OF_RANGE)
        .with("minimum", MIN_FREQUENCY_HZ)
        .with("maximum", MAX_FREQUENCY_HZ)
}

/// Longest override key echoed in a path, in characters.
const MAX_KEY_CHARS: usize = 64;

/// Profile overrides: an object of known parameters, each with a value of its kind inside its hard
/// limits. Each problem is reported at `processing.profileOverrides.<key>`.
fn check_overrides(path: &str, value: &Value, report: &mut ValidationReport) {
    let Value::Object(map) = value else {
        report.push(wrong_type(path, "object", value));
        return;
    };
    for (key, value) in map {
        let entry = format!(
            "{path}.{}",
            key.chars().take(MAX_KEY_CHARS).collect::<String>()
        );
        let Some(parameter) = Parameter::from_key(key) else {
            report.push(ValidationIssue::error(entry, code::UNKNOWN_KEY));
            continue;
        };
        if let Err(problem) = override_value(parameter, value) {
            report.push(problem.at(&entry, value));
        }
    }
}

/// Why an override value is refused.
enum OverrideProblem {
    WrongType(&'static str),
    Limit(LimitError),
}

impl OverrideProblem {
    fn at(self, path: &str, value: &Value) -> ValidationIssue {
        match self {
            Self::WrongType(expected) => wrong_type(path, expected, value),
            Self::Limit(LimitError::OutOfRange { minimum, maximum }) => {
                ValidationIssue::error(path, code::OUT_OF_RANGE)
                    .with("minimum", minimum)
                    .with("maximum", maximum)
            }
            Self::Limit(LimitError::NotPowerOfTwo) => {
                ValidationIssue::error(path, code::NOT_POWER_OF_TWO)
            }
        }
    }
}

/// The value of one override as the profile stores it (flags as `0`/`1`).
fn override_value(parameter: Parameter, value: &Value) -> Result<u32, OverrideProblem> {
    let found = match (parameter.kind(), value) {
        (ParameterKind::Flag, Value::Bool(flag)) => return Ok(u32::from(*flag)),
        (ParameterKind::Flag, _) => return Err(OverrideProblem::WrongType("boolean")),
        (ParameterKind::Number, Value::Number(number)) => {
            if let Some(found) = number.as_u64() {
                found
            } else if number.is_i64() {
                // Negative: below every minimum.
                0
            } else {
                return Err(OverrideProblem::WrongType("integer"));
            }
        }
        (ParameterKind::Number, _) => return Err(OverrideProblem::WrongType("integer")),
    };
    let out_of_range = LimitError::OutOfRange {
        minimum: parameter.minimum(),
        maximum: parameter.maximum(),
    };
    let found = u32::try_from(found).map_err(|_| OverrideProblem::Limit(out_of_range))?;
    parameter.check(found).map_err(OverrideProblem::Limit)?;
    Ok(found)
}

fn check_integer(field: &FieldDescriptor, value: &Value, report: &mut ValidationReport) {
    let Value::Number(number) = value else {
        report.push(wrong_type(field.key, "integer", value));
        return;
    };
    let in_range = if let Some(found) = number.as_i64() {
        field.minimum.is_none_or(|min| found >= min) && field.maximum.is_none_or(|max| found <= max)
    } else if number.is_u64() {
        // Above the largest i64: outside every limit that exists.
        false
    } else {
        report.push(wrong_type(field.key, "integer", value));
        return;
    };
    if !in_range {
        let mut issue = ValidationIssue::error(field.key, code::OUT_OF_RANGE);
        if let Some(min) = field.minimum {
            issue = issue.with("minimum", min);
        }
        if let Some(max) = field.maximum {
            issue = issue.with("maximum", max);
        }
        report.push(issue);
    }
}

/// A list of texts: the array limit, then each entry with `check_item`, which returns the format
/// name (and a length limit when that was the failure).
fn check_list(
    field: &FieldDescriptor,
    value: &Value,
    report: &mut ValidationReport,
    check_item: impl Fn(&FieldDescriptor, &str) -> Result<(), (&'static str, Option<usize>)>,
) {
    let Value::Array(items) = value else {
        report.push(wrong_type(field.key, "array", value));
        return;
    };
    if let Some(max) = field.max_items.filter(|max| items.len() > *max) {
        report.push(ValidationIssue::error(field.key, code::TOO_MANY_ITEMS).with("maxItems", max));
        return;
    }
    for (index, item) in items.iter().enumerate() {
        let path = format!("{}[{index}]", field.key);
        let Some(text) = item.as_str() else {
            report.push(wrong_type(&path, "string", item));
            continue;
        };
        match check_item(field, text) {
            Ok(()) => {}
            Err((_, Some(max))) => {
                report.push(ValidationIssue::error(path, code::TOO_LONG).with("maxLength", max));
            }
            Err((format, None)) => {
                report.push(
                    ValidationIssue::error(path, code::INVALID_FORMAT).with("format", format),
                );
            }
        }
    }
}

/// Shape of a path: a bounded, non-empty text without NUL, with no `.` or `..` component.
/// Whether it is absolute or a forbidden location is decided on the resolved document
/// ([`super::cross_field`]).
fn check_path(field: &FieldDescriptor, text: &str, report: &mut ValidationReport) {
    let path = field.key;
    if field.max_length.is_some_and(|max| text.len() > max) {
        report
            .push(ValidationIssue::error(path, code::TOO_LONG).with("maxLength", field.max_length));
    } else if text.is_empty() || text.contains('\0') {
        report.push(ValidationIssue::error(path, code::INVALID_FORMAT).with("format", "path"));
    } else if text.split(['/', '\\']).any(|part| part == "..") {
        report.push(ValidationIssue::error(path, code::PATH_TRAVERSAL));
    } else if text.split(['/', '\\']).any(|part| part == ".") {
        report.push(ValidationIssue::error(path, code::PATH_NOT_NORMALIZED));
    }
}

/// The `storage.textIndex*` options of a document that passed the field rules.
fn read_text_index(document: &Map<String, Value>, storage: &mut Storage) -> Option<()> {
    if let Some(value) = lookup(document, "storage.textIndexEnabled") {
        storage.text_index_enabled = value.as_bool()?;
    }
    if let Some(value) = lookup(document, "storage.textIndexDcsAllPlatforms") {
        storage.text_index_dcs_all_platforms = value.as_bool()?;
    }
    if let Some(value) = lookup(document, "storage.textIndexDcsFilterFile") {
        value
            .as_str()?
            .clone_into(&mut storage.text_index_dcs_filter_file);
    }
    for (key, target) in [
        (
            "storage.textIndexFlushSeconds",
            &mut storage.text_index_flush_seconds,
        ),
        (
            "storage.textIndexFlushBatch",
            &mut storage.text_index_flush_batch,
        ),
        (
            "storage.textIndexBufferRecords",
            &mut storage.text_index_buffer_records,
        ),
        (
            "storage.textIndexBufferMib",
            &mut storage.text_index_buffer_mib,
        ),
        (
            "storage.textIndexBulletinDays",
            &mut storage.text_index_bulletin_days,
        ),
        ("storage.textIndexDcsDays", &mut storage.text_index_dcs_days),
        ("storage.textIndexMaxMib", &mut storage.text_index_max_mib),
    ] {
        if let Some(value) = lookup(document, key) {
            *target = value.as_u64()?;
        }
    }
    Some(())
}

/// The `storage` section of a document that passed the field rules.
fn storage_from_document(document: &Map<String, Value>) -> Option<Storage> {
    let mut storage = Storage::default();
    if let Some(value) = lookup(document, "storage.productsDir") {
        storage.products_dir = PathBuf::from(value.as_str()?);
    }
    if let Some(value) = lookup(document, "storage.minFreeMib") {
        storage.min_free_mib = value.as_u64()?;
    }
    if let Some(value) = lookup(document, "storage.retentionPolicies") {
        storage.retention_policies = crate::schema::policies_from_value(value)?;
    }
    if let Some(value) = lookup(document, "storage.retentionIntervalMinutes") {
        storage.retention_interval_minutes = value.as_u64()?;
    }
    if let Some(value) = lookup(document, "storage.keepOnlyImages") {
        storage.keep_only_images = value.as_bool()?;
    }
    if let Some(value) = lookup(document, "storage.keepOriginalImageFiles") {
        storage.keep_original_image_files = value.as_bool()?;
    }
    if let Some(value) = lookup(document, "storage.keepEmwinText") {
        storage.keep_emwin_text = value.as_bool()?;
    }
    if let Some(value) = lookup(document, "storage.keepEmwinGraphics") {
        storage.keep_emwin_graphics = value.as_bool()?;
    }
    if let Some(value) = lookup(document, "storage.keepTextMessages") {
        storage.keep_text_messages = value.as_bool()?;
    }
    if let Some(value) = lookup(document, "storage.backupIntervalHours") {
        storage.backup_interval_hours = value.as_u64()?;
    }
    if let Some(value) = lookup(document, "storage.backupKeep") {
        storage.backup_keep = value.as_u64()?;
    }
    for (key, target) in [
        (
            "storage.bulletinBudgetMib",
            &mut storage.bulletin_budget_mib,
        ),
        (
            "storage.bulletinAlertGraceDays",
            &mut storage.bulletin_alert_grace_days,
        ),
        (
            "storage.bulletinFollowDays",
            &mut storage.bulletin_follow_days,
        ),
        (
            "storage.bulletinMaxEventDays",
            &mut storage.bulletin_max_event_days,
        ),
    ] {
        if let Some(value) = lookup(document, key) {
            *target = value.as_u64()?;
        }
    }
    read_text_index(document, &mut storage)?;
    if let Some(value) = lookup(document, "storage.bulletinFollow") {
        value.as_str()?.clone_into(&mut storage.bulletin_follow);
    }
    if let Some(value) = lookup(document, "storage.bulletinDropClasses") {
        value
            .as_str()?
            .clone_into(&mut storage.bulletin_drop_classes);
    }
    if let Some(value) = lookup(document, "storage.keepDcsFiles") {
        storage.keep_dcs_files = value.as_bool()?;
    }
    if let Some(value) = lookup(document, "storage.keepOtherFiles") {
        storage.keep_other_files = value.as_bool()?;
    }
    let store = match lookup(document, "plugins.goesHritStoreLritFiles") {
        Some(value) => value.as_bool()?,
        None => Plugins::default().goes_hrit_store_lrit_files,
    };
    storage.follow_store_lrit_files(store, |name| {
        lookup(document, &format!("storage.{name}")).is_some()
    });
    Some(storage)
}

/// The `images` section of a document that passed the field rules.
fn images_from_document(document: &Map<String, Value>) -> Option<Images> {
    let mut images = Images::default();
    if let Some(value) = lookup(document, "images.thumbnailSize") {
        images.thumbnail_size = u32::try_from(value.as_u64()?).ok()?;
    }
    if let Some(value) = lookup(document, "images.previewMaxSide") {
        images.preview_max_side = u32::try_from(value.as_u64()?).ok()?;
    }
    if let Some(value) = lookup(document, "images.tileSize") {
        images.tile_size = u32::try_from(value.as_u64()?).ok()?;
    }
    if let Some(value) = lookup(document, "images.jpegQuality") {
        images.jpeg_quality = u8::try_from(value.as_u64()?).ok()?;
    }
    if let Some(value) = lookup(document, "images.tilesKeepDays") {
        images.tiles_keep_days = u32::try_from(value.as_u64()?).ok()?;
    }
    if let Some(value) = lookup(document, "images.animationMaxFrames") {
        images.animation_max_frames = u32::try_from(value.as_u64()?).ok()?;
    }
    if let Some(value) = lookup(document, "images.animationFfmpegPath") {
        value
            .as_str()?
            .clone_into(&mut images.animation_ffmpeg_path);
    }
    if let Some(value) = lookup(document, "images.animationMaxExportMib") {
        images.animation_max_export_mib = u32::try_from(value.as_u64()?).ok()?;
    }
    if let Some(value) = lookup(document, "images.colourFalseColour") {
        images.colour_false_colour = value.as_bool()?;
    }
    if let Some(value) = lookup(document, "images.colourInfrared") {
        images.colour_infrared = value.as_bool()?;
    }
    if let Some(value) = lookup(document, "images.colourRegionFd") {
        images.colour_region_fd = value.as_bool()?;
    }
    if let Some(value) = lookup(document, "images.colourRegionM1") {
        images.colour_region_m1 = value.as_bool()?;
    }
    if let Some(value) = lookup(document, "images.colourRegionM2") {
        images.colour_region_m2 = value.as_bool()?;
    }
    if let Some(value) = lookup(document, "images.colourWaitMinutes") {
        images.colour_wait_minutes = u32::try_from(value.as_u64()?).ok()?;
    }
    if let Some(value) = lookup(document, "images.discardIncomplete") {
        images.discard_incomplete = value.as_bool()?;
    }
    if let Some(value) = lookup(document, "images.minimumCompletePercent") {
        images.minimum_complete_percent = u8::try_from(value.as_u64()?).ok()?;
    }
    if let Some(value) = lookup(document, "images.simpleTypeColour") {
        images.simple_type_colour = value.as_bool()?;
    }
    if let Some(value) = lookup(document, "images.simpleTypeClouds") {
        images.simple_type_clouds = value.as_bool()?;
    }
    if let Some(value) = lookup(document, "images.simpleTypeMoisture") {
        images.simple_type_moisture = value.as_bool()?;
    }
    if let Some(value) = lookup(document, "images.simpleTypeStorms") {
        images.simple_type_storms = value.as_bool()?;
    }
    if let Some(value) = lookup(document, "images.simpleTypeSeaTemperature") {
        images.simple_type_sea_temperature = value.as_bool()?;
    }
    if let Some(value) = lookup(document, "images.simpleTypeGroundTemperature") {
        images.simple_type_ground_temperature = value.as_bool()?;
    }
    if let Some(value) = lookup(document, "images.simpleTypeCloudHeight") {
        images.simple_type_cloud_height = value.as_bool()?;
    }
    if let Some(value) = lookup(document, "images.publicGallery") {
        images.public_gallery = crate::schema::public_gallery_from_value(value)?;
    }
    if let Some(value) = lookup(document, "images.watermark") {
        images.watermark = crate::schema::watermark_from_value(value)?;
    }
    // Task 249: without the keys, the master switch and the rules follow the easy mode.
    images.enhanced_products = match lookup(document, "images.enhancedProducts") {
        Some(value) => value.as_bool()?,
        None => images.easy_mode_on(),
    };
    images.enhancement_rules = match lookup(document, "images.enhancementRules") {
        Some(value) => crate::schema::rules_from_value(value)?,
        None => images.following_rules(),
    };
    Some(images)
}

/// The `monitoring` section of a document that passed the field rules.
fn monitoring_from_document(document: &Map<String, Value>) -> Option<Monitoring> {
    let mut monitoring = Monitoring::default();
    if let Some(value) = lookup(document, "monitoring.qualityHistory") {
        monitoring.quality_history = crate::schema::quality_history_from_value(value)?;
    }
    if let Some(value) = lookup(document, "monitoring.metricsHistory") {
        monitoring.metrics_history = crate::schema::metrics_history_from_value(value)?;
    }
    Some(monitoring)
}

/// The `alerts` section of a document that passed the field rules.
fn alerts_from_document(document: &Map<String, Value>) -> Option<Alerts> {
    let mut alerts = Alerts::default();
    if let Some(value) = lookup(document, "alerts.rules") {
        alerts.rules = crate::schema::alert_rules_from_value(value)?;
    }
    if let Some(value) = lookup(document, "alerts.noise") {
        alerts.noise = crate::schema::alert_noise_from_value(value)?;
    }
    if let Some(value) = lookup(document, "alerts.channels") {
        alerts.channels = crate::schema::alert_channels_from_value(value)?;
    }
    Some(alerts)
}

/// The `database` section of a document that passed the field rules.
fn database_from_document(document: &Map<String, Value>) -> Option<Database> {
    let mut database = Database::default();
    let text = |key: &str| lookup(document, key).map(Value::as_str);
    if let Some(value) = text("database.backend") {
        database.backend = DatabaseBackend::parse(value?)?;
    }
    if let Some(value) = text("database.sqliteFile") {
        database.sqlite_file = PathBuf::from(value?);
    }
    if let Some(value) = text("database.host") {
        value?.clone_into(&mut database.host);
    }
    if let Some(value) = lookup(document, "database.port") {
        database.port = u16::try_from(value.as_u64()?).ok()?;
    }
    if let Some(value) = text("database.name") {
        value?.clone_into(&mut database.name);
    }
    if let Some(value) = text("database.user") {
        value?.clone_into(&mut database.user);
    }
    if let Some(value) = text("database.tlsMode") {
        database.tls_mode = TlsMode::parse(value?)?;
    }
    if let Some(value) = text("database.caFile") {
        value?.clone_into(&mut database.ca_file);
    }
    if let Some(value) = lookup(document, "database.connectTimeoutSeconds") {
        database.connect_timeout_seconds = value.as_u64()?;
    }
    Some(database)
}

/// Builds the typed document from a document that passed the field rules. A missing option takes
/// its default. `None` only when a value the rules accepted cannot be read, which the caller
/// treats as an error.
#[allow(clippy::too_many_lines)] // one section after another
pub(crate) fn settings_from_document(document: &Map<String, Value>) -> Option<Settings> {
    let text = |key: &str| lookup(document, key).map(Value::as_str);
    let mut general = General::default();
    if let Some(value) = text("general.dataDir") {
        general.data_dir = PathBuf::from(value?);
    }
    if let Some(value) = text("general.logLevel") {
        general.log_level = LogLevel::parse(value?)?;
    }
    if let Some(value) = lookup(document, "general.resumeAfterUnexpectedShutdown") {
        general.resume_after_unexpected_shutdown = value.as_bool()?;
    }
    if let Some(value) = lookup(document, "general.crashLoopLimit") {
        general.crash_loop_limit = value.as_u64()?;
    }
    if let Some(value) = lookup(document, "general.crashLoopWindowMinutes") {
        general.crash_loop_window_minutes = value.as_u64()?;
    }
    let mut network = Network::default();
    if let Some(value) = text("network.listenAddress") {
        network.listen_address = value?.parse().ok()?;
    }
    if let Some(value) = lookup(document, "network.port") {
        network.port = u16::try_from(value.as_u64()?).ok()?;
    }
    if let Some(value) = lookup(document, "network.allowedHosts") {
        network.allowed_hosts = value
            .as_array()?
            .iter()
            .map(|item| Some(item.as_str()?.to_ascii_lowercase()))
            .collect::<Option<Vec<_>>>()?;
    }
    if let Some(value) = text("network.https") {
        network.https = HttpsMode::parse(value?)?;
    }
    if let Some(value) = text("network.certificateFile") {
        value?.clone_into(&mut network.certificate_file);
    }
    if let Some(value) = text("network.privateKeyFile") {
        value?.clone_into(&mut network.private_key_file);
    }
    if let Some(value) = lookup(document, "network.httpRedirectPort") {
        network.http_redirect_port = u16::try_from(value.as_u64()?).ok()?;
    }
    if let Some(value) = lookup(document, "network.phoneHttpsPort") {
        network.phone_https_port = u16::try_from(value.as_u64()?).ok()?;
    }
    if let Some(value) = lookup(document, "network.trustedProxies") {
        network.trusted_proxies = value
            .as_array()?
            .iter()
            .map(|item| Some(item.as_str()?.to_owned()))
            .collect::<Option<Vec<_>>>()?;
    }
    let mut security = Security::default();
    if let Some(value) = lookup(document, "security.sessionIdleMinutes") {
        security.session_idle_minutes = value.as_u64()?;
    }
    if let Some(value) = lookup(document, "security.sessionLifetimeDays") {
        security.session_lifetime_days = value.as_u64()?;
    }
    if let Some(value) = lookup(document, "security.wsMaxConnections") {
        security.ws_max_connections = value.as_u64()?;
    }
    if let Some(value) = lookup(document, "security.wsMaxConnectionsPerUser") {
        security.ws_max_connections_per_user = value.as_u64()?;
    }
    if let Some(value) = lookup(document, "security.wsMaxConnectionsPerAddress") {
        security.ws_max_connections_per_address = value.as_u64()?;
    }
    if let Some(value) = lookup(document, "security.rateLimitEnabled") {
        security.rate_limit_enabled = value.as_bool()?;
    }
    if let Some(value) = lookup(document, "security.rateLimitReadPerMinute") {
        security.rate_limit_read_per_minute = value.as_u64()?;
    }
    if let Some(value) = lookup(document, "security.rateLimitWritePerMinute") {
        security.rate_limit_write_per_minute = value.as_u64()?;
    }
    if let Some(value) = lookup(document, "security.rateLimitHeavyPerMinute") {
        security.rate_limit_heavy_per_minute = value.as_u64()?;
    }
    if let Some(value) = lookup(document, "security.rateLimitBurstSeconds") {
        security.rate_limit_burst_seconds = value.as_u64()?;
    }
    if let Some(value) = lookup(document, "security.httpHeaderReadTimeoutSeconds") {
        security.http_header_read_timeout_seconds = value.as_u64()?;
    }
    if let Some(value) = lookup(document, "security.httpMaxConnections") {
        security.http_max_connections = value.as_u64()?;
    }
    let mut antenna = Antenna::default();
    if let Some(value) = lookup(document, "antenna.station") {
        antenna.station = crate::schema::station_from_value(value)?;
    }
    if let Some(value) = lookup(document, "antenna.antenna") {
        antenna.unit = crate::schema::antenna_unit_from_value(value)?;
    }
    if let Some(value) = lookup(document, "antenna.pointing") {
        antenna.pointing = crate::schema::pointing_from_value(value)?;
    }
    if let Some(value) = lookup(document, "antenna.orbitalData") {
        antenna.orbital_data = crate::schema::orbital_data_from_value(value)?;
    }
    let mut interface = Interface::default();
    if let Some(value) = text("interface.language") {
        interface.language = InterfaceLanguage::parse(value?)?;
    }
    for (key, names, slot) in [
        (
            "interface.dashboardStyle",
            &crate::schema::DASHBOARD_STYLES[..],
            &mut interface.dashboard_style,
        ),
        (
            "interface.dashboardPreset",
            &crate::schema::DASHBOARD_PRESETS[..],
            &mut interface.dashboard_preset,
        ),
        (
            "interface.theme",
            &crate::schema::THEMES[..],
            &mut interface.theme,
        ),
        (
            "interface.density",
            &crate::schema::DENSITIES[..],
            &mut interface.density,
        ),
        (
            "interface.menuVariant",
            &crate::schema::MENU_VARIANTS[..],
            &mut interface.menu_variant,
        ),
    ] {
        if let Some(value) = text(key) {
            let value = value?;
            if !names.contains(&value) {
                return None;
            }
            value.clone_into(slot);
        }
    }
    let mut sdr = Sdr::default();
    if let Some(value) = lookup(document, "sdr.scanIntervalSeconds") {
        sdr.scan_interval_seconds = value.as_u64()?;
    }
    if let Some(value) = lookup(document, "sdr.simulatedDevicesEnabled") {
        sdr.simulated_devices_enabled = value.as_bool()?;
    }
    if let Some(value) = lookup(document, "sdr.maxConnectedDevices") {
        sdr.max_connected_devices = value.as_u64()?;
    }
    if let Some(value) = lookup(document, "sdr.devices") {
        sdr.devices = crate::schema::devices_from_value(value)?;
    }
    if let Some(value) = lookup(document, "sdr.playbackFiles") {
        sdr.playback_files = crate::schema::playback_files_from_value(value)?;
    }
    if let Some(value) = lookup(document, "sdr.remoteSources") {
        sdr.remote_sources = crate::schema::remote_sources_from_value(value)?;
    }
    let mut processing = Processing::default();
    if let Some(value) = lookup(document, "processing.profileOverrides") {
        let mut overrides = ProfileOverrides::new();
        for (key, value) in value.as_object()? {
            let parameter = Parameter::from_key(key)?;
            let value = override_value(parameter, value).ok()?;
            overrides.set(parameter, value).ok()?;
        }
        processing.profile_overrides = overrides;
    }
    let mut satellites = Satellites::default();
    if let Some(value) = lookup(document, "satellites.selection") {
        for (key, value) in value.as_object()? {
            satellites
                .selection
                .insert(key.clone(), value.as_str()?.to_owned());
        }
    }
    if let Some(value) = lookup(document, "satellites.frequencyOverrides") {
        for (key, value) in value.as_object()? {
            satellites
                .frequency_overrides
                .insert(key.clone(), value.as_u64()?);
        }
    }
    let mut pipelines = Pipelines::default();
    if let Some(value) = lookup(document, "pipelines.instances") {
        pipelines.instances = crate::schema::instances_from_value(value)?;
    }
    let mut plugins = Plugins::default();
    if let Some(value) = lookup(document, "plugins.goesHritStoreLritFiles") {
        plugins.goes_hrit_store_lrit_files = value.as_bool()?;
    }
    Some(Settings {
        general,
        network,
        interface,
        security,
        sdr,
        satellites,
        pipelines,
        processing,
        storage: storage_from_document(document)?,
        images: images_from_document(document)?,
        antenna,
        monitoring: monitoring_from_document(document)?,
        alerts: alerts_from_document(document)?,
        database: database_from_document(document)?,
        plugins,
    })
}
