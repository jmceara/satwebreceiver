// SPDX-License-Identifier: GPL-3.0-or-later

//! Persistence of `satwebreceiver.json` (task 029): atomic write, previous good copy,
//! pre-migration copy, serialized saves with external change detection, and load-and-recover of
//! an invalid file at startup.
//!
//! Operator reference: `docs/operations/recovery.md`. Every function here does file I/O; it runs
//! on the startup path or on the I/O side, never on acquisition or DSP threads
//! (`docs/architecture/threading.md`).

mod atomic_write;
mod external_change;
mod good_copy;
mod names;
mod recovery;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde_json::Value;
use swr_core::{StandardState, StateReason};

pub use atomic_write::WriteStep;
pub use good_copy::MAX_PRESERVED_INVALID;
pub use names::FileNames;
pub use recovery::{Fallback, Finding, MAX_RECOVERY_RECORDS, RecordedError, RecoveryRecord};

use atomic_write::Copy;
use external_change::ContentHash;

use crate::error::ConfigError;
use crate::loader::{CommandLine, Environment, LoadInput, MAX_FILE_BYTES, load, read_file};
use crate::migration::{self, OLDEST_VERSION};
use crate::schema::{SCHEMA_VERSION, SCHEMA_VERSION_KEY, Settings};
use crate::settings::{Note, Origin, Severity};
use crate::validation::{ValidationIssue, Validator};

/// Code of the `Warning` state while a recovery is not acknowledged.
pub const RECOVERED_STATE_CODE: &str = "config.recovered_from_invalid_file";

/// How the configuration file was found at startup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// No file (first start): the defaults are in use, without a warning. The file is created by
    /// the first save.
    Missing,
    /// A valid file of the current schema version.
    Loaded,
    /// A valid file of an older schema version: the original was preserved and the migrated
    /// document written (or, if that failed, the migration is repeated in memory).
    Migrated {
        /// Schema version of the file found.
        from: u64,
    },
    /// The file was invalid and was replaced; the record says how.
    Recovered(RecoveryRecord),
}

/// Result of [`open`].
#[derive(Debug)]
pub struct Opened {
    /// The store, to hand to [`ConfigManager::with_store`](crate::ConfigManager::with_store).
    pub store: ConfigStore,
    /// The document in use, validated, with the default data directory filled in when the file
    /// does not set one. Overrides from the environment and the command line are not applied.
    pub settings: Settings,
    /// Text of the document in use, for [`load`] with the overrides; `None` when there is no
    /// file.
    pub text: Option<String>,
    /// How the file was found.
    pub outcome: Outcome,
    /// Notes for the System log (leftovers removed, recovery, migration).
    pub notes: Vec<Note>,
}

/// Owner of the configuration file on disk: the only writer.
#[derive(Debug)]
pub struct ConfigStore {
    names: FileNames,
    default_data_dir: PathBuf,
    state: Mutex<StoreState>,
    fault: Mutex<Option<WriteStep>>,
}

#[derive(Debug)]
struct StoreState {
    /// Hash of the main file as last loaded or written; `None` when it did not exist.
    known: Option<ContentHash>,
    /// Schema version of the main file when it is older than the current one (its migration
    /// was not written back): the next save preserves it first.
    older_version: Option<u64>,
    /// Recoveries not yet acknowledged, oldest first.
    records: Vec<RecoveryRecord>,
}

/// A document read from a file that passed every check.
struct Checked {
    settings: Settings,
    warnings: Vec<ValidationIssue>,
    version: u64,
}

/// Opens the configuration file at startup: removes leftover temporary files, reads the file
/// and, when it is invalid, preserves it, falls back to the previous good copy or the defaults,
/// writes the document in use as the main file and records what happened.
///
/// `path` is the configuration file and `default_data_dir` the absolute data directory used when
/// the file does not set `general.dataDir`; `validator` is the validation gate of the run.
///
/// # Errors
/// Only [`ConfigError::Read`]: the file exists but cannot be read (a permission problem is not an
/// invalid file, and nothing is changed). Every invalid content is recovered.
pub fn open(
    path: &Path,
    default_data_dir: &Path,
    validator: &Validator,
) -> Result<Opened, ConfigError> {
    let names = FileNames::new(path);
    let mut notes = Vec::new();
    let (removed, failed) = atomic_write::remove_leftovers(&names);
    for name in removed {
        notes.push(warning(format!(
            "removed leftover temporary file {name} of an interrupted configuration save"
        )));
    }
    for (name, error) in failed {
        notes.push(warning(format!(
            "cannot remove leftover temporary file {name}: {error}"
        )));
    }
    let records = recovery::read_records(&names.recovery(), &mut notes);
    let store = ConfigStore {
        names,
        default_data_dir: default_data_dir.to_path_buf(),
        state: Mutex::new(StoreState {
            known: None,
            older_version: None,
            records,
        }),
        fault: Mutex::new(None),
    };
    let text = match read_file(path) {
        Ok(None) => {
            // `load` reports the missing file when it is given no text.
            let settings = store.defaults();
            return Ok(Opened {
                store,
                settings,
                text: None,
                outcome: Outcome::Missing,
                notes,
            });
        }
        Ok(Some(text)) => text,
        Err(error @ ConfigError::Read { .. }) => return Err(error),
        Err(error) => return Ok(store.recover(&error, None, validator, notes)),
    };
    match store.check(&text, validator) {
        Ok(checked) => {
            for issue in &checked.warnings {
                notes.push(warning(format!(
                    "configuration warning at `{}`: {} ({})",
                    issue.path,
                    issue.message(),
                    issue.code
                )));
            }
            if checked.version < SCHEMA_VERSION {
                let from = checked.version;
                let text = store.write_back_migration(&text, from, &mut notes);
                return Ok(Opened {
                    store,
                    settings: checked.settings,
                    text: Some(text),
                    outcome: Outcome::Migrated { from },
                    notes,
                });
            }
            store.lock().known = Some(ContentHash::of(text.as_bytes()));
            Ok(Opened {
                store,
                settings: checked.settings,
                text: Some(text),
                outcome: Outcome::Loaded,
                notes,
            })
        }
        Err(error) => Ok(store.recover(&error, Some(&text), validator, notes)),
    }
}

impl ConfigStore {
    /// The fixed names of the configuration files.
    #[must_use]
    pub fn names(&self) -> &FileNames {
        &self.names
    }

    /// The recoveries not yet acknowledged, oldest first (for the API of task 034).
    #[must_use]
    pub fn recovery_records(&self) -> Vec<RecoveryRecord> {
        self.lock().records.clone()
    }

    /// `Warning` with the latest recovery while one is not acknowledged, `Available` otherwise.
    #[must_use]
    pub fn state(&self) -> StandardState {
        match self.lock().records.last() {
            Some(record) => {
                StandardState::Warning(StateReason::new(RECOVERED_STATE_CODE, record.summary()))
            }
            None => StandardState::Available,
        }
    }

    /// The operator acknowledged the recoveries: the record file is removed. Preserved invalid
    /// files are kept.
    ///
    /// # Errors
    /// [`ConfigError::Write`] when the record file cannot be removed (the records stay).
    pub fn acknowledge_recovery(&self) -> Result<(), ConfigError> {
        let mut state = self.lock();
        recovery::write_records(&self.names, &[])?;
        state.records.clear();
        Ok(())
    }

    /// Makes the next save fail at `step`, once. For the fault-injection tests only.
    #[doc(hidden)]
    pub fn inject_fault(&self, step: WriteStep) {
        *self.fault.lock().unwrap_or_else(PoisonError::into_inner) = Some(step);
    }

    /// Writes a validated document as the main file, atomically, keeping the file in use as the
    /// previous good copy. Saves are serialized by the state lock.
    ///
    /// # Errors
    /// [`ConfigError::ExternalChange`] when the file on disk is not the one last loaded or
    /// written (nothing is written); [`ConfigError::Write`] when a step fails (the main file is
    /// a complete document; it is the new one only if the failure came after the rename);
    /// [`ConfigError::Read`] when the file on disk cannot be read for the comparison.
    pub(crate) fn save(&self, settings: &Settings) -> Result<(), ConfigError> {
        let mut text = settings.to_json()?;
        text.push('\n');
        let mut state = self.lock();
        let main = self.names.main();
        let disk = external_change::on_disk(main).map_err(|source| ConfigError::Read {
            path: main.to_path_buf(),
            source,
        })?;
        if !external_change::unchanged(state.known, disk.as_ref().map(|(_, hash)| *hash)) {
            return Err(ConfigError::ExternalChange {
                path: main.to_path_buf(),
            });
        }
        let previous = self.names.previous();
        let pre_migration = state
            .older_version
            .map(|version| self.names.pre_migration(version))
            .filter(|path| !path.exists());
        let mut copies = Vec::new();
        if let Some((bytes, _)) = &disk {
            // The file in use passed validation when it was loaded or written, and it is
            // unchanged since: only such a file becomes the previous good copy.
            if let Some(path) = &pre_migration {
                copies.push(Copy { path, bytes });
            }
            copies.push(Copy {
                path: &previous,
                bytes,
            });
        }
        let fault = self
            .fault
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let mut hook = |step| {
            if fault == Some(step) {
                Err(io::Error::other(format!("injected fault at {step:?}")))
            } else {
                Ok(())
            }
        };
        match atomic_write::replace(&self.names, main, text.as_bytes(), &copies, &mut hook) {
            Ok(()) => {
                state.known = Some(ContentHash::of(text.as_bytes()));
                state.older_version = None;
                Ok(())
            }
            Err(failure) => {
                if failure.replaced {
                    // The new document is in place, only its durability is uncertain.
                    state.known = Some(ContentHash::of(text.as_bytes()));
                    state.older_version = None;
                }
                Err(ConfigError::Write {
                    path: failure.path,
                    source: failure.source,
                })
            }
        }
    }

    /// Reads and checks the file on disk for an explicit reload. On success the file becomes the
    /// one known; on failure nothing changes.
    pub(crate) fn read_for_reload(
        &self,
        validator: &Validator,
    ) -> Result<(Settings, Vec<ValidationIssue>), ConfigError> {
        let mut state = self.lock();
        let main = self.names.main();
        let read_error = |source| ConfigError::Read {
            path: main.to_path_buf(),
            source,
        };
        let (bytes, hash) = external_change::on_disk(main)
            .map_err(read_error)?
            .ok_or_else(|| read_error(io::Error::from(io::ErrorKind::NotFound)))?;
        if bytes.len() as u64 > MAX_FILE_BYTES {
            return Err(ConfigError::TooLarge {
                path: main.to_path_buf(),
                limit: MAX_FILE_BYTES,
            });
        }
        let text = String::from_utf8(bytes).map_err(|_| ConfigError::Malformed {
            path: main.to_path_buf(),
            line: 0,
            column: 0,
            reason: "the content is not valid UTF-8".to_owned(),
        })?;
        let checked = self.check(&text, validator)?;
        state.known = Some(hash);
        state.older_version = (checked.version < SCHEMA_VERSION).then_some(checked.version);
        Ok((checked.settings, checked.warnings))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, StoreState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The default document, with the data directory of this run.
    fn defaults(&self) -> Settings {
        let mut settings = Settings::default();
        settings.general.data_dir.clone_from(&self.default_data_dir);
        settings
    }

    /// Every check a file must pass: reading, migration, shape and field rules, then the whole
    /// validation gate on the typed document (the data directory filled in when absent).
    fn check(&self, text: &str, validator: &Validator) -> Result<Checked, ConfigError> {
        let loaded = load(&LoadInput {
            file: Some(text),
            path: self.names.main(),
            cli: &CommandLine::default(),
            env: &Environment::default(),
        })?;
        let default_data_dir = loaded.origin("general.dataDir") == Some(Origin::Default);
        let mut settings = loaded.settings;
        if default_data_dir {
            settings.general.data_dir.clone_from(&self.default_data_dir);
        }
        let valid = validator.validate_settings(&settings)?;
        Ok(Checked {
            settings: valid.settings,
            warnings: valid.warnings,
            version: schema_version(text),
        })
    }

    /// Writes the migrated form of an older file, the original preserved first under its
    /// version name. Returns the text in use: the migrated one, or the original when writing
    /// failed (the migration is then repeated in memory at every start).
    fn write_back_migration(&self, original: &str, from: u64, notes: &mut Vec<Note>) -> String {
        let Some(migrated) = migrated_text(original, from) else {
            self.lock().known = Some(ContentHash::of(original.as_bytes()));
            return original.to_owned();
        };
        self.write_migrated(original, &migrated, from, notes)
    }

    fn write_migrated(
        &self,
        original: &str,
        migrated: &str,
        from: u64,
        notes: &mut Vec<Note>,
    ) -> String {
        let mut state = self.lock();
        let preserved = self.names.pre_migration(from);
        let copies: Vec<Copy<'_>> = if preserved.exists() {
            Vec::new()
        } else {
            vec![Copy {
                path: &preserved,
                bytes: original.as_bytes(),
            }]
        };
        match atomic_write::replace(
            &self.names,
            self.names.main(),
            migrated.as_bytes(),
            &copies,
            &mut |_| Ok(()),
        ) {
            Ok(()) => {
                state.known = Some(ContentHash::of(migrated.as_bytes()));
                notes.push(Note {
                    severity: Severity::Info,
                    message: format!(
                        "configuration migrated from schema version {from} to {SCHEMA_VERSION}; original preserved as {}",
                        file_name(&preserved)
                    ),
                });
                migrated.to_owned()
            }
            Err(failure) => {
                notes.push(warning(format!(
                    "cannot write the migrated configuration ({}): the migration is repeated in memory",
                    failure.source
                )));
                if failure.replaced {
                    state.known = Some(ContentHash::of(migrated.as_bytes()));
                    migrated.to_owned()
                } else {
                    state.known = Some(ContentHash::of(original.as_bytes()));
                    state.older_version = Some(from);
                    original.to_owned()
                }
            }
        }
    }

    /// Recovery of an invalid file: preserve, fall back, rewrite, record.
    fn recover(
        self,
        error: &ConfigError,
        text: Option<&str>,
        validator: &Validator,
        mut notes: Vec<Note>,
    ) -> Opened {
        let found = recovery::finding(error, text);
        let errors = recovery::errors_of(error);
        let now = recovery::now();
        let preserved = match good_copy::preserve_invalid(&self.names, &now.stamp) {
            Ok(path) => {
                let (removed, failed) = good_copy::prune_invalid(&self.names);
                for name in removed {
                    notes.push(warning(format!(
                        "removed the oldest preserved invalid configuration file {name} (at most {MAX_PRESERVED_INVALID} are kept)"
                    )));
                }
                for (name, error) in failed {
                    notes.push(warning(format!(
                        "cannot remove the old preserved invalid configuration file {name}: {error}"
                    )));
                }
                Some(path)
            }
            Err(error) => {
                notes.push(warning(format!(
                    "cannot preserve the invalid configuration file ({error}); it is left in place and not overwritten"
                )));
                None
            }
        };
        let (used, settings, content) =
            if let Some((settings, content)) = self.previous_good(validator, &mut notes) {
                (Fallback::PreviousGood, settings, content)
            } else {
                let settings = self.defaults();
                let content = settings
                    .to_json()
                    .map(|mut json| {
                        json.push('\n');
                        json
                    })
                    .unwrap_or_default();
                (Fallback::Defaults, settings, content)
            };
        let mut main_rewritten = false;
        if preserved.is_some() && !content.is_empty() {
            match atomic_write::replace(
                &self.names,
                self.names.main(),
                content.as_bytes(),
                &[],
                &mut |_| Ok(()),
            ) {
                Ok(()) => {
                    main_rewritten = true;
                    self.lock().known = Some(ContentHash::of(content.as_bytes()));
                }
                Err(failure) => {
                    if failure.replaced {
                        main_rewritten = true;
                        self.lock().known = Some(ContentHash::of(content.as_bytes()));
                    }
                    notes.push(warning(format!(
                        "cannot write the recovered configuration as the main file: {}",
                        failure.source
                    )));
                }
            }
        }
        let record = RecoveryRecord {
            time: now.rfc3339,
            found,
            errors,
            used,
            preserved_file: preserved.as_deref().map(file_name),
            main_rewritten,
        };
        notes.push(warning(record.summary()));
        for recorded in &record.errors {
            notes.push(warning(format!(
                "invalid configuration: `{}` {} ({})",
                recorded.path, recorded.message, recorded.code
            )));
        }
        {
            let mut state = self.lock();
            state.records.push(record.clone());
            let excess = state.records.len().saturating_sub(MAX_RECOVERY_RECORDS);
            state.records.drain(..excess);
            if let Err(error) = recovery::write_records(&self.names, &state.records) {
                notes.push(warning(format!(
                    "cannot write the configuration recovery record: {error}"
                )));
            }
        }
        Opened {
            store: self,
            settings,
            text: Some(content),
            outcome: Outcome::Recovered(record),
            notes,
        }
    }

    /// The previous good copy when it exists and passes every check.
    fn previous_good(
        &self,
        validator: &Validator,
        notes: &mut Vec<Note>,
    ) -> Option<(Settings, String)> {
        let path = self.names.previous();
        let result = read_file(&path).and_then(|text| match text {
            None => Ok(None),
            Some(text) => self
                .check(&text, validator)
                .map(|checked| Some((checked.settings, text))),
        });
        match result {
            Ok(found) => found,
            Err(error) => {
                notes.push(warning(format!(
                    "the previous good copy {} cannot be used either ({}); it is left in place",
                    file_name(&path),
                    error.code()
                )));
                None
            }
        }
    }
}

/// Schema version of a document text that already passed the checks.
fn schema_version(text: &str) -> u64 {
    serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}'))
        .ok()
        .and_then(|value| value.get(SCHEMA_VERSION_KEY).and_then(Value::as_u64))
        .unwrap_or(OLDEST_VERSION)
}

/// The migrated form of an older document, as formatted JSON.
fn migrated_text(original: &str, from: u64) -> Option<String> {
    let value = serde_json::from_str::<Value>(original.trim_start_matches('\u{feff}')).ok()?;
    let Value::Object(map) = value else {
        return None;
    };
    let migrated = migration::migrate(map, from).ok()?;
    let mut text = serde_json::to_string_pretty(&Value::Object(migrated)).ok()?;
    text.push('\n');
    Some(text)
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

fn warning(message: String) -> Note {
    Note {
        severity: Severity::Warning,
        message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(dir: &Path) -> ConfigStore {
        ConfigStore {
            names: FileNames::new(&dir.join("satwebreceiver.json")),
            default_data_dir: dir.to_path_buf(),
            state: Mutex::new(StoreState {
                known: None,
                older_version: None,
                records: Vec::new(),
            }),
            fault: Mutex::new(None),
        }
    }

    // Synthetic texts: the write-back alone, apart from any real migration step (the version 1
    // file is covered by `tests/recovery.rs`).
    #[test]
    fn a_migrated_file_is_written_after_the_original_is_preserved_under_its_version() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        std::fs::write(store.names.main(), "{\"old\": true}").unwrap();
        let mut notes = Vec::new();
        let text = store.write_migrated("{\"old\": true}", "{\"new\": true}\n", 0, &mut notes);
        assert_eq!(text, "{\"new\": true}\n");
        assert_eq!(
            std::fs::read_to_string(store.names.main()).unwrap(),
            "{\"new\": true}\n"
        );
        assert_eq!(
            std::fs::read_to_string(store.names.pre_migration(0)).unwrap(),
            "{\"old\": true}"
        );
        assert_eq!(
            store.lock().known,
            Some(ContentHash::of(b"{\"new\": true}\n"))
        );
        assert!(notes[0].message.contains("satwebreceiver.v0.json"));
        // A second migration from the same version never overwrites the first original.
        store.write_migrated("{\"other\": 1}", "{\"new\": 2}\n", 0, &mut notes);
        assert_eq!(
            std::fs::read_to_string(store.names.pre_migration(0)).unwrap(),
            "{\"old\": true}"
        );
    }

    #[test]
    fn the_schema_version_of_a_text_defaults_to_the_oldest() {
        assert_eq!(schema_version("{}"), OLDEST_VERSION);
        assert_eq!(schema_version("{\"schemaVersion\": 1}"), 1);
        assert_eq!(
            migrated_text("{\"schemaVersion\": 1}", 1).as_deref(),
            Some("{\n  \"schemaVersion\": 2\n}\n")
        );
    }
}
