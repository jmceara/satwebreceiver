// SPDX-License-Identifier: GPL-3.0-or-later

//! Contract through which modules of higher layers contribute rules for their own section.
//! The trait lives here so that `swr-config` depends on none of them; the composition root
//! registers the implementations.

use std::fmt::Debug;

use serde_json::Value;

use super::errors::ValidationReport;
use crate::schema::Section;

/// Validator of one section, registered with [`super::Validator::register`].
///
/// It receives the whole candidate document (the document may be malformed in its section, so
/// it must not assume a shape) and adds the issues of its own section to the report. Every
/// issue path starts with the key of that section. It must be a pure function of the document:
/// no I/O and no access to devices. Checks that depend on connected hardware belong to the
/// module that owns the hardware, when the option is used.
pub trait SectionValidator: Send + Sync + Debug {
    /// The section this validator is responsible for.
    fn section(&self) -> Section;

    /// Adds the issues found in the section to `report`.
    fn validate(&self, document: &Value, report: &mut ValidationReport);
}
