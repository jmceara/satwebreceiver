// SPDX-License-Identifier: GPL-3.0-or-later

//! Data of a newer version (task 141): a program installed over the data of a newer one does not
//! start. Going on would mean the default settings instead of the ones of the station, no history
//! and, without the accounts, no sign-in. Nothing is written before the refusal.

use std::io::Write;
use std::path::Path;

use swr_config::ConfigError;
use swr_storage::db::{NewerStore, newer_stores};

use crate::exit::ExitStatus;

/// What to do, after what was found.
const ADVICE: &str = "nothing was changed: install the newer version again, or put back the copies made before the update (docs/operations/update.md)";

/// The refusal for a configuration read but not opened yet; any other error is not of this module.
pub fn configuration(error: &ConfigError) -> Option<String> {
    matches!(error, ConfigError::UnsupportedVersion { .. })
        .then(|| format!("written by a newer version of the application: {error}; {ADVICE}"))
}

/// The refusal for the databases of the station.
pub fn databases(settings: &swr_config::Database, data_dir: &Path) -> Option<String> {
    let newer = newer_stores(settings, data_dir);
    if newer.is_empty() {
        return None;
    }
    let list: Vec<String> = newer
        .iter()
        .map(
            |NewerStore {
                 file,
                 found,
                 supported,
             }| {
                format!("{file} has schema {found}, this version supports up to {supported}")
            },
        )
        .collect();
    Some(format!(
        "written by a newer version of the application, in {}: {}; {ADVICE}",
        data_dir.display(),
        list.join("; ")
    ))
}

/// Prints the refusal: logging does not exist yet.
pub fn refuse(message: &str) -> ExitStatus {
    let _ = writeln!(std::io::stderr(), "error: {message}");
    ExitStatus::NewerData
}
