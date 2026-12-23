// SPDX-License-Identifier: GPL-3.0-or-later

//! Applying a verified archive (task 030), all or nothing:
//!
//! 1. a safety backup of the current state (a failure stops here: nothing changed);
//! 2. the configuration document, through the manager (validated, written atomically);
//! 3. the database records, replaced in one transaction of the store;
//! 4. the integrity check of the store.
//!
//! A failure after step 2 puts the previous configuration document back; a failure after step 3
//! also puts the records of the safety backup back. The result names the options that take
//! effect only after a restart.

use std::path::Path;

use serde_json::Value;

use super::archive;
use super::verify::Prepared;
use super::{BackupError, BackupKind, Backups};

/// What a restore did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreReport {
    /// The safety backup taken before (its identifier).
    pub safety_backup: String,
    /// Options of the restored configuration that take effect after a restart.
    pub restart_required: Vec<String>,
    /// Records restored.
    pub records: u64,
}

/// A step of the apply after which a failure needs a rollback.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Configuration,
    Database,
}

pub(crate) fn apply(
    backups: &Backups,
    prepared: &Prepared,
    staging: &Path,
) -> Result<RestoreReport, BackupError> {
    let shared = &backups.shared;
    // 1. The safety backup.
    let safety = backups.create_blocking(BackupKind::Safety)?;
    // 2. The configuration.
    let config = &shared.config;
    let before = config.snapshot();
    let previous = before
        .settings()
        .to_value()
        .map_err(|_| BackupError::Io("configuration".into()))?;
    config
        .apply_document(before.revision(), &prepared.document)
        .map_err(|error| BackupError::ConfigurationInvalid(error.code().to_owned()))?;
    if let Err(error) = fault(backups, super::FaultPoint::Configuration) {
        return Err(rollback(
            backups,
            &previous,
            None,
            staging,
            Step::Configuration,
            &error,
        ));
    }
    // 3. The database.
    let summary = match shared.database.replace_blocking(prepared.export.clone()) {
        Ok(summary) => summary,
        Err(error) => {
            return Err(rollback(
                backups,
                &previous,
                None,
                staging,
                Step::Configuration,
                &BackupError::Database(error),
            ));
        }
    };
    // 4. The check.
    let checked = fault(backups, super::FaultPoint::Database).and_then(|()| {
        let report = shared.database.integrity_blocking()?;
        if report.ok {
            Ok(())
        } else {
            Err(BackupError::DatabaseInvalid("integrity".into()))
        }
    });
    if let Err(error) = checked {
        return Err(rollback(
            backups,
            &previous,
            Some(&safety.id),
            staging,
            Step::Database,
            &error,
        ));
    }
    Ok(RestoreReport {
        safety_backup: safety.id,
        restart_required: config
            .restart_pending()
            .into_iter()
            .map(str::to_owned)
            .collect(),
        records: summary.rows,
    })
}

#[cfg(test)]
fn fault(backups: &Backups, at: super::FaultPoint) -> Result<(), BackupError> {
    let injected = *super::lock(&backups.shared.fault);
    if injected == Some(at) {
        Err(BackupError::Io("injected".into()))
    } else {
        Ok(())
    }
}

#[cfg(not(test))]
#[allow(clippy::unnecessary_wraps)] // the test build injects failures here
fn fault(_backups: &Backups, _at: super::FaultPoint) -> Result<(), BackupError> {
    Ok(())
}

/// Puts the previous state back and returns the error to report: [`BackupError::RestoreFailed`]
/// with the cause, or [`BackupError::RollbackFailed`] when a step of the rollback failed too.
fn rollback(
    backups: &Backups,
    previous: &Value,
    safety: Option<&str>,
    staging: &Path,
    reached: Step,
    cause: &BackupError,
) -> BackupError {
    let shared = &backups.shared;
    let mut failed = Vec::new();
    if reached == Step::Database {
        let restored = safety
            .ok_or(BackupError::NotFound)
            .and_then(|id| backups.path_of(id))
            .and_then(|path| {
                let directory = staging.join("rollback");
                super::private_dir(&directory)?;
                let extracted = archive::read(&path, &shared.options.limits, &directory)?;
                shared
                    .database
                    .replace_blocking(extracted.database)
                    .map_err(BackupError::Database)
            });
        if restored.is_err() {
            failed.push("database");
        }
    }
    let config = &shared.config;
    if config
        .apply_document(config.snapshot().revision(), previous)
        .is_err()
    {
        failed.push("configuration");
    }
    let detail = cause.code().to_owned();
    if failed.is_empty() {
        BackupError::RestoreFailed(detail)
    } else {
        BackupError::RollbackFailed(format!("{detail}; not put back: {}", failed.join(", ")))
    }
}
