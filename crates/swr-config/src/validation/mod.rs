// SPDX-License-Identifier: GPL-3.0-or-later

//! The single validation gate of the configuration document (task 028).
//!
//! Validation is a pure function of the candidate document (plus the registered validators): no
//! file access, no device access, deterministic. That keeps it usable on load, before saving, in
//! dry run and on restore. A document is validated completely; only a document without errors
//! becomes typed [`Settings`], and that is the only thing the manager accepts.
//!
//! Order: structure (shape, unknown keys, size, version), field rules driven by the descriptors,
//! cross-field rules on the typed document, then the validators registered by higher layers.

mod alerts;
mod antenna;
mod antenna_unit;
mod cross_field;
mod enhancement;
mod errors;
mod fields;
mod monitoring;
mod orbital;
mod pipelines;
mod pointing;
mod public_gallery;
mod registry;
mod remote_sources;
mod retention;
mod sdr;
mod structural;
mod watermark;

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Map, Value};

pub use cross_field::rules;
pub use errors::{ISSUE_CODES, IssueSeverity, MAX_ISSUES, ValidationIssue, ValidationReport, code};
pub use registry::SectionValidator;
pub use retention::enabling_issues as retention_enabling_issues;

use crate::descriptor;
use crate::error::ConfigError;
use crate::schema::Settings;

/// What the rules need to know about the environment, given by the composition root so that the
/// validation itself stays free of I/O.
#[derive(Debug, Clone, Default)]
pub struct ValidationContext {
    /// Directory that holds the executable; a data directory may not be this directory.
    pub executable_dir: Option<PathBuf>,
}

/// A valid document and the warnings found in it.
#[derive(Debug, Clone, PartialEq)]
pub struct Validated {
    /// The typed document.
    pub settings: Settings,
    /// Warnings; they do not block the document.
    pub warnings: Vec<ValidationIssue>,
}

/// The validation gate: the built-in rules plus the validators registered for sections of higher
/// layers (`SectionValidator`). Cheap to clone.
#[derive(Debug, Clone, Default)]
pub struct Validator {
    context: ValidationContext,
    sections: Vec<Arc<dyn SectionValidator>>,
}

impl Validator {
    /// A validator with the built-in rules.
    #[must_use]
    pub fn new(context: ValidationContext) -> Self {
        Self {
            context,
            sections: Vec::new(),
        }
    }

    /// Registers the validator of a section. Called by the composition root.
    pub fn register(&mut self, validator: Arc<dyn SectionValidator>) {
        self.sections.push(validator);
    }

    /// Validates a candidate document completely.
    ///
    /// # Errors
    /// Returns every error found (up to [`MAX_ISSUES`] issues) when there is at least one.
    pub fn validate(&self, document: &Value) -> Result<Validated, ValidationReport> {
        let mut report = ValidationReport::new();
        let fields = descriptor::fields();
        let map = structural::check(document, &fields, &mut report);
        if let Some(map) = map {
            fields::check(map, &fields, &mut report);
        }
        let typed = match map {
            Some(map) if !report.has_errors() => {
                let typed = fields::settings_from_document(map);
                if typed.is_none() {
                    // The field rules accepted a value the reader cannot use: never apply it.
                    report.push(ValidationIssue::error("", code::INVALID_FORMAT));
                }
                typed
            }
            _ => None,
        };
        if let Some(settings) = &typed {
            cross_field::check(settings, &self.context, &mut report);
        }
        if map.is_some() {
            for validator in &self.sections {
                validator.validate(document, &mut report);
            }
        }
        match typed {
            Some(settings) if !report.has_errors() => Ok(Validated {
                settings,
                warnings: report.into_warnings(),
            }),
            _ => Err(report),
        }
    }

    /// Validates the typed document: the same rules, applied to the document it writes as. Used
    /// on load (the effective settings, after the overrides) and by the manager.
    ///
    /// # Errors
    /// [`ConfigError::Validation`] with the report, or [`ConfigError::Serialize`] when the
    /// document cannot be represented as JSON.
    pub fn validate_settings(&self, settings: &Settings) -> Result<Validated, ConfigError> {
        let document = settings.to_value()?;
        self.validate(&document).map_err(ConfigError::Validation)
    }

    /// Dry run: the issues of a candidate document, applying nothing.
    #[must_use]
    pub fn dry_run(&self, document: &Value) -> ValidationReport {
        match self.validate(document) {
            Ok(valid) => {
                let mut report = ValidationReport::new();
                for warning in valid.warnings {
                    report.push(warning);
                }
                report
            }
            Err(report) => report,
        }
    }

    /// Dry run of a candidate text: parse (size checked first) and validate.
    #[must_use]
    pub fn dry_run_text(&self, text: &str) -> ValidationReport {
        match structural::parse_text(text) {
            Ok(document) => self.dry_run(&document),
            Err(issue) => {
                let mut report = ValidationReport::new();
                report.push(issue);
                report
            }
        }
    }
}

/// Shape and field rules of a document already read from the file (migrated, top-level object):
/// the part of validation that does not depend on the other sources of the effective values.
pub(crate) fn check_shape(document: &Map<String, Value>) -> ValidationReport {
    let mut report = ValidationReport::new();
    let fields = descriptor::fields();
    structural::check_object(document, &fields, &mut report);
    fields::check(document, &fields, &mut report);
    report
}
