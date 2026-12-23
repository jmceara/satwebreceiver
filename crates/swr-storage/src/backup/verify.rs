// SPDX-License-Identifier: GPL-3.0-or-later

//! The validation chain of an archive (task 030), the same for a verification and before a
//! restore, in this order: the container ([`archive::read`]: type, size, entry count and total
//! size, entry names, checksums, format version); the manifest, its versions and its agreement
//! with the entries; the configuration document (newer refused, older migrated, then the full
//! validation of the manager with the machine-local options of the station); the database
//! export, restored into a private SQLite file in the staging directory at its own schema version,
//! migrated to the current one, checked for integrity, and exported again for the restore.
//! Nothing outside the staging directory is written.

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use serde_json::Value;
use swr_config::backup::{BackupDocumentError, keep_machine_local, restore_document};

use super::archive::{self, Extracted};
use super::manifest::{Manifest, ManifestError};
use super::{BackupError, BackupKind, Backups, owner_only_file};
use crate::db::backends::SqliteBackend;
use crate::db::contract::{Backend, Purpose};
use crate::db::{DbError, export, migrations};

/// What a verification found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyReport {
    /// Who made the backup.
    pub kind: BackupKind,
    /// Version of the application that made it.
    pub application: String,
    /// When it was made.
    pub created_at: String,
    /// Engine that was exported.
    pub database_engine: String,
    /// Schema version of the configuration document in the archive.
    pub configuration_schema_version: u64,
    /// Schema version of the database export in the archive.
    pub database_schema_version: u32,
    /// Whether a restore migrates the configuration document.
    pub configuration_migrated: bool,
    /// Whether a restore migrates the database.
    pub database_migrated: bool,
    /// Tables and records of the database export.
    pub tables: usize,
    /// Records of the database export.
    pub records: u64,
    /// Length of the content once inflated, in bytes.
    pub content_bytes: u64,
}

/// An archive that passed the chain, ready to be applied.
#[derive(Debug, Clone)]
pub(crate) struct Prepared {
    pub(crate) report: VerifyReport,
    /// The configuration document to apply: migrated, with the machine-local options of the
    /// station, validated.
    pub(crate) document: Value,
    /// The database export at the current schema version, in the staging directory.
    pub(crate) export: PathBuf,
}

#[allow(clippy::needless_pass_by_value)] // used as `map_err(manifest_error)`
fn manifest_error(error: ManifestError) -> BackupError {
    match error {
        ManifestError::Invalid(field) => BackupError::Invalid(format!("manifest {field}")),
        ManifestError::Newer(version) => BackupError::Newer(format!("manifest format {version}")),
    }
}

fn database_error(error: DbError) -> BackupError {
    match error {
        DbError::Io(kind) => BackupError::Io(kind),
        other => BackupError::DatabaseInvalid(other.code().to_owned()),
    }
}

/// Runs the chain on the archive at `path`.
pub(crate) fn prepare(
    backups: &Backups,
    path: &Path,
    staging: &Path,
) -> Result<Prepared, BackupError> {
    let shared = &backups.shared;
    let extracted = archive::read(path, &shared.options.limits, staging)?;
    let manifest = Manifest::parse(&extracted.manifest).map_err(manifest_error)?;
    check_entries(&manifest, &extracted)?;
    // Versions: newer is refused, older is migrated.
    let supported_configuration = swr_config::SCHEMA_VERSION;
    if manifest.configuration_schema_version > supported_configuration {
        return Err(BackupError::Newer(format!(
            "configuration schema {}",
            manifest.configuration_schema_version
        )));
    }
    let known = shared.database.migrations();
    let latest = known.last().map_or(0, |m| m.number);
    if manifest.database_schema_version > latest {
        return Err(BackupError::Newer(format!(
            "database schema {}",
            manifest.database_schema_version
        )));
    }
    let document = configuration(backups, &manifest, &extracted.configuration)?;
    let export = staging.join("database-current.jsonl");
    let (tables, records) = database(
        backups,
        &known,
        manifest.database_schema_version,
        &extracted.database,
        &staging.join("check.sqlite"),
        &export,
    )?;
    let content_bytes = extracted.entries.iter().map(|e| e.size).sum();
    Ok(Prepared {
        report: VerifyReport {
            kind: manifest.kind,
            application: manifest.application.clone(),
            created_at: manifest.created_at.clone(),
            database_engine: manifest.database_engine.clone(),
            configuration_schema_version: manifest.configuration_schema_version,
            database_schema_version: manifest.database_schema_version,
            configuration_migrated: manifest.configuration_schema_version < supported_configuration,
            database_migrated: manifest.database_schema_version < latest,
            tables,
            records,
            content_bytes,
        },
        document,
        export,
    })
}

/// The manifest lists the entries the container holds, with the same lengths and checksums.
fn check_entries(manifest: &Manifest, extracted: &Extracted) -> Result<(), BackupError> {
    let held = &extracted.entries[1..];
    if manifest.entries.as_slice() == held {
        Ok(())
    } else {
        Err(BackupError::Invalid("checksum".into()))
    }
}

fn configuration(
    backups: &Backups,
    manifest: &Manifest,
    path: &Path,
) -> Result<Value, BackupError> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(swr_config::backup::MAX_BACKUP_DOCUMENT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    let (mut document, found) = restore_document(&bytes).map_err(|error| match error {
        BackupDocumentError::Newer { found, .. } => {
            BackupError::Newer(format!("configuration schema {found}"))
        }
        BackupDocumentError::Invalid => BackupError::ConfigurationInvalid("document".into()),
        BackupDocumentError::Migration(_) => BackupError::ConfigurationInvalid("migration".into()),
    })?;
    if found != manifest.configuration_schema_version {
        return Err(BackupError::Invalid(
            "manifest configurationSchemaVersion".into(),
        ));
    }
    let config = &backups.shared.config;
    let current = config
        .snapshot()
        .settings()
        .to_value()
        .map_err(|_| BackupError::Io("configuration".into()))?;
    keep_machine_local(&mut document, &current);
    let report = config.dry_run(&document);
    let errors: Vec<String> = report
        .errors()
        .map(|issue| format!("{} {}", issue.path, issue.code))
        .take(5)
        .collect();
    if errors.is_empty() {
        Ok(document)
    } else {
        Err(BackupError::ConfigurationInvalid(errors.join("; ")))
    }
}

/// Restores the export into a private SQLite file at `version`, migrates it to the current
/// version, checks it and exports it again to `output`. Returns the tables and records.
fn database(
    backups: &Backups,
    known: &[migrations::Migration],
    version: u32,
    input: &Path,
    scratch: &Path,
    output: &Path,
) -> Result<(usize, u64), BackupError> {
    let backend = SqliteBackend::new(scratch);
    let result = (|| {
        backend.prepare().map_err(database_error)?;
        let mut session = backend.connect(Purpose::Write).map_err(database_error)?;
        let older = known
            .iter()
            .take_while(|m| m.number <= version)
            .copied()
            .collect::<Vec<_>>();
        if older.last().map(|m| m.number) != Some(version) {
            return Err(BackupError::DatabaseInvalid("schema version".into()));
        }
        migrations::apply(
            session.as_mut(),
            &older,
            0,
            &backups.shared.options.app_version,
        )
        .map_err(database_error)?;
        let mut reader = BufReader::new(File::open(input)?);
        let summary =
            export::import(session.as_mut(), &older, &mut reader).map_err(database_error)?;
        migrations::apply(
            session.as_mut(),
            known,
            version,
            &backups.shared.options.app_version,
        )
        .map_err(database_error)?;
        let findings = backend
            .integrity(session.as_mut())
            .map_err(database_error)?;
        if let Some(first) = findings.first() {
            return Err(BackupError::DatabaseInvalid(
                first.chars().take(120).collect(),
            ));
        }
        let mut out = BufWriter::new(owner_only_file(output)?);
        export::export(
            session.as_mut(),
            known,
            &mut out,
            &backups.shared.options.app_version,
        )
        .map_err(database_error)?;
        out.flush()?;
        Ok((summary.tables, summary.rows))
    })();
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut name = scratch.as_os_str().to_owned();
        name.push(suffix);
        let _ = std::fs::remove_file(PathBuf::from(name));
    }
    result
}
