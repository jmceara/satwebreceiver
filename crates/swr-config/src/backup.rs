// SPDX-License-Identifier: GPL-3.0-or-later

//! The configuration document in a backup (task 030): what a backup carries and what a restore
//! accepts. The archive itself belongs to `swr-storage`; this module owns the document.
//!
//! A backup carries the stored document ([`backup_document`]) without any value marked secret by
//! its descriptor (none is secret yet: the credentials live in the credential store, which is
//! never backed up). A restore reads the document as untrusted input ([`restore_document`]):
//! a JSON object with a schema version not newer than this version's, migrated by the steps of
//! [`crate::migration`] when older. The machine-local options ([`MACHINE_LOCAL`]) are then taken
//! from the current document ([`keep_machine_local`]), so a backup restores into the database the
//! station is configured with and keeps its data directory. The full validation is the manager's.

use serde_json::{Map, Value};

use crate::schema::{SCHEMA_VERSION, SCHEMA_VERSION_KEY, Settings};
use crate::{ConfigError, fields, migration};

/// Longest configuration document a backup may carry, in bytes.
pub const MAX_BACKUP_DOCUMENT_BYTES: usize = 4 << 20;

/// Options a restore never takes from the backup: they describe the machine, not the station.
/// A whole section is named by its key; an option by `section.option`.
pub const MACHINE_LOCAL: &[&str] = &["database", "general.dataDir"];

/// Why a configuration document of a backup is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BackupDocumentError {
    /// Not a JSON object, too large, or without a usable schema version.
    #[error("the configuration document of the backup is not valid")]
    Invalid,
    /// Written by a newer version of the application.
    #[error(
        "the configuration document has schema version {found}; this version reads up to {supported}"
    )]
    Newer {
        /// Version of the document.
        found: u64,
        /// Newest version this application reads.
        supported: u64,
    },
    /// A migration step refused the document.
    #[error("the configuration document could not be migrated: {0}")]
    Migration(String),
}

/// The document a backup carries: the stored settings, without any secret value.
///
/// # Errors
/// [`ConfigError::Serialize`] when the settings cannot be represented as JSON.
pub fn backup_document(settings: &Settings) -> Result<Value, ConfigError> {
    let mut document = settings.to_value()?;
    for field in fields().iter().filter(|f| f.secret) {
        if let Some((section, option)) = field.key.split_once('.')
            && let Some(Value::Object(values)) = document.get_mut(section)
        {
            values.remove(option);
        }
    }
    Ok(document)
}

/// Reads the bytes of a backup document: a JSON object of at most
/// [`MAX_BACKUP_DOCUMENT_BYTES`], with a schema version not newer than [`SCHEMA_VERSION`],
/// migrated to it when older. Returns the document and the version it had.
///
/// # Errors
/// See [`BackupDocumentError`].
pub fn restore_document(bytes: &[u8]) -> Result<(Value, u64), BackupDocumentError> {
    if bytes.len() > MAX_BACKUP_DOCUMENT_BYTES {
        return Err(BackupDocumentError::Invalid);
    }
    let Ok(Value::Object(document)) = serde_json::from_slice::<Value>(bytes) else {
        return Err(BackupDocumentError::Invalid);
    };
    let found = document
        .get(SCHEMA_VERSION_KEY)
        .and_then(Value::as_u64)
        .filter(|v| *v >= migration::OLDEST_VERSION)
        .ok_or(BackupDocumentError::Invalid)?;
    if found > SCHEMA_VERSION {
        return Err(BackupDocumentError::Newer {
            found,
            supported: SCHEMA_VERSION,
        });
    }
    let migrated = migration::migrate(document, found)
        .map_err(|error| BackupDocumentError::Migration(format!("{error:?}")))?;
    Ok((Value::Object(migrated), found))
}

/// Replaces the [`MACHINE_LOCAL`] options of `restored` with those of `current` (removed when
/// `current` has none).
pub fn keep_machine_local(restored: &mut Value, current: &Value) {
    let Some(target) = restored.as_object_mut() else {
        return;
    };
    for key in MACHINE_LOCAL {
        match key.split_once('.') {
            None => match current.get(*key) {
                Some(value) => {
                    target.insert((*key).to_owned(), value.clone());
                }
                None => {
                    target.remove(*key);
                }
            },
            Some((section, option)) => {
                let value = current.get(section).and_then(|s| s.get(option)).cloned();
                let entry = target
                    .entry(section.to_owned())
                    .or_insert_with(|| Value::Object(Map::new()));
                if let Some(values) = entry.as_object_mut() {
                    match value {
                        Some(value) => {
                            values.insert(option.to_owned(), value);
                        }
                        None => {
                            values.remove(option);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Decision of task 396 (ADR-043): the backup carries the *name* of the watermark logo, in the
    /// configuration, and not the picture. The archive has the three entries of its format version 1, so
    /// a restored station that does not have the file asks for it again (the interface says so); the name
    /// is made from the content, so the same picture uploaded again is the same file and the same marked
    /// copies.
    #[test]
    fn the_backup_keeps_the_name_of_the_watermark_logo_and_restores_it() {
        let mut settings = Settings::default();
        settings.images.watermark.logo.file = "logo-0123456789abcdef.png".to_owned();
        let document = backup_document(&settings).unwrap();
        assert_eq!(
            document["images"]["watermark"]["logo"]["file"],
            json!("logo-0123456789abcdef.png")
        );
        let bytes = serde_json::to_vec(&document).unwrap();
        let (restored, _) = restore_document(&bytes).unwrap();
        assert_eq!(
            restored["images"]["watermark"]["logo"]["file"],
            json!("logo-0123456789abcdef.png")
        );
    }

    #[test]
    fn the_backup_document_is_the_stored_document() {
        let settings = Settings::default();
        let document = backup_document(&settings).unwrap();
        assert_eq!(document, settings.to_value().unwrap());
        assert_eq!(document[SCHEMA_VERSION_KEY], json!(SCHEMA_VERSION));
    }

    #[test]
    fn a_restored_document_is_checked_and_migrated() {
        let current = serde_json::to_vec(&Settings::default().to_value().unwrap()).unwrap();
        let (document, found) = restore_document(&current).unwrap();
        assert_eq!(found, SCHEMA_VERSION);
        assert_eq!(document[SCHEMA_VERSION_KEY], json!(SCHEMA_VERSION));

        let old = json!({
            "schemaVersion": 1,
            "network": { "allowUnauthenticatedRemote": true, "port": 8080 }
        });
        let (document, found) = restore_document(&serde_json::to_vec(&old).unwrap()).unwrap();
        assert_eq!(found, 1);
        assert_eq!(document["schemaVersion"], json!(SCHEMA_VERSION));
        assert!(
            document["network"]
                .get("allowUnauthenticatedRemote")
                .is_none()
        );

        let newer = json!({ "schemaVersion": SCHEMA_VERSION + 1 });
        assert_eq!(
            restore_document(&serde_json::to_vec(&newer).unwrap()),
            Err(BackupDocumentError::Newer {
                found: SCHEMA_VERSION + 1,
                supported: SCHEMA_VERSION
            })
        );
        for bad in [
            b"[]".to_vec(),
            b"not json".to_vec(),
            b"{}".to_vec(),
            br#"{"schemaVersion": 0}"#.to_vec(),
            br#"{"schemaVersion": "2"}"#.to_vec(),
            vec![b' '; MAX_BACKUP_DOCUMENT_BYTES + 1],
        ] {
            assert_eq!(restore_document(&bad), Err(BackupDocumentError::Invalid));
        }
    }

    #[test]
    fn machine_local_options_come_from_the_current_document() {
        let mut restored = json!({
            "general": { "dataDir": "/old", "stationName": "Restored" },
            "database": { "backend": "postgresql" }
        });
        let current = json!({
            "general": { "dataDir": "/srv/swr", "stationName": "Current" },
            "database": { "backend": "sqlite" }
        });
        keep_machine_local(&mut restored, &current);
        assert_eq!(restored["general"]["dataDir"], json!("/srv/swr"));
        assert_eq!(restored["general"]["stationName"], json!("Restored"));
        assert_eq!(restored["database"], json!({ "backend": "sqlite" }));

        let mut restored = json!({ "general": { "dataDir": "/old" }, "database": {} });
        keep_machine_local(&mut restored, &json!({}));
        assert!(restored.get("database").is_none());
        assert!(restored["general"].get("dataDir").is_none());
    }
}
