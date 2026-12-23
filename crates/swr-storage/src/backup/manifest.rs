// SPDX-License-Identifier: GPL-3.0-or-later

//! The manifest of a backup archive (task 030; stable contract,
//! `docs/operations/backup.md#manifest`): a JSON object, the first entry of the archive.
//!
//! ```json
//! {"format": "satwebreceiver-backup", "formatVersion": 1, "kind": "manual",
//!  "application": "0.4.0", "createdAt": "2026-11-25T14:30:00Z",
//!  "configurationSchemaVersion": 2, "databaseSchemaVersion": 19, "databaseEngine": "sqlite",
//!  "entries": [{"name": "configuration.json", "size": 1234, "sha256": "…"},
//!              {"name": "database.jsonl", "size": 5678, "sha256": "…"}]}
//! ```

use serde_json::{Value, json};

use super::BackupKind;
use super::archive::{CONFIGURATION_ENTRY, DATABASE_ENTRY, Entry};

/// Name of the format.
pub const BACKUP_FORMAT: &str = "satwebreceiver-backup";
/// Version of the manifest this version writes and reads.
pub const MANIFEST_VERSION: u64 = 1;
const MAX_TEXT: usize = 64;
const ENGINES: [&str; 3] = ["sqlite", "postgresql", "mariadb"];

/// What a manifest says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// Who made the backup.
    pub kind: BackupKind,
    /// Version of the application that made it.
    pub application: String,
    /// Creation time, UTC, RFC 3339 to the second.
    pub created_at: String,
    /// Schema version of the configuration document.
    pub configuration_schema_version: u64,
    /// Schema version of the database export.
    pub database_schema_version: u32,
    /// Engine of the database that was exported.
    pub database_engine: String,
    /// The configuration and database entries, in archive order.
    pub entries: Vec<Entry>,
}

/// Why a manifest is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestError {
    /// Not a well-formed manifest; the name of the first field found wrong.
    Invalid(&'static str),
    /// A manifest of a newer format version.
    Newer(u64),
}

impl Manifest {
    /// The JSON text of the manifest.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let entries: Vec<Value> = self
            .entries
            .iter()
            .map(|e| json!({ "name": e.name, "size": e.size, "sha256": e.sha256 }))
            .collect();
        let value = json!({
            "format": BACKUP_FORMAT,
            "formatVersion": MANIFEST_VERSION,
            "kind": self.kind.name(),
            "application": self.application,
            "createdAt": self.created_at,
            "configurationSchemaVersion": self.configuration_schema_version,
            "databaseSchemaVersion": self.database_schema_version,
            "databaseEngine": self.database_engine,
            "entries": entries,
        });
        serde_json::to_vec_pretty(&value).unwrap_or_default()
    }

    /// Reads a manifest, checking every field.
    ///
    /// # Errors
    /// See [`ManifestError`].
    pub fn parse(bytes: &[u8]) -> Result<Self, ManifestError> {
        use ManifestError::Invalid;
        let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(bytes) else {
            return Err(Invalid("manifest"));
        };
        if map.get("format").and_then(Value::as_str) != Some(BACKUP_FORMAT) {
            return Err(Invalid("format"));
        }
        let version = map
            .get("formatVersion")
            .and_then(Value::as_u64)
            .ok_or(Invalid("formatVersion"))?;
        if version > MANIFEST_VERSION {
            return Err(ManifestError::Newer(version));
        }
        if version != MANIFEST_VERSION {
            return Err(Invalid("formatVersion"));
        }
        let text = |key: &'static str| {
            map.get(key)
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty() && t.len() <= MAX_TEXT && !t.contains(char::is_control))
                .map(str::to_owned)
                .ok_or(Invalid(key))
        };
        let kind = BackupKind::from_name(&text("kind")?).ok_or(Invalid("kind"))?;
        let application = text("application")?;
        let created_at = text("createdAt")?;
        let database_engine = text("databaseEngine")?;
        if !ENGINES.contains(&database_engine.as_str()) {
            return Err(Invalid("databaseEngine"));
        }
        let configuration_schema_version = map
            .get("configurationSchemaVersion")
            .and_then(Value::as_u64)
            .filter(|v| *v >= 1)
            .ok_or(Invalid("configurationSchemaVersion"))?;
        let database_schema_version = map
            .get("databaseSchemaVersion")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .filter(|v| *v >= 1)
            .ok_or(Invalid("databaseSchemaVersion"))?;
        let listed = map
            .get("entries")
            .and_then(Value::as_array)
            .filter(|items| items.len() == 2)
            .ok_or(Invalid("entries"))?;
        let mut entries = Vec::with_capacity(2);
        for (item, name) in listed.iter().zip([CONFIGURATION_ENTRY, DATABASE_ENTRY]) {
            if item.get("name").and_then(Value::as_str) != Some(name) {
                return Err(Invalid("entries"));
            }
            let size = item
                .get("size")
                .and_then(Value::as_u64)
                .ok_or(Invalid("entries"))?;
            let sha256 = item
                .get("sha256")
                .and_then(Value::as_str)
                .filter(|h| {
                    h.len() == 64
                        && h.bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                })
                .ok_or(Invalid("entries"))?;
            entries.push(Entry {
                name,
                size,
                sha256: sha256.to_owned(),
            });
        }
        Ok(Self {
            kind,
            application,
            created_at,
            configuration_schema_version,
            database_schema_version,
            database_engine,
            entries,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Manifest {
        Manifest {
            kind: BackupKind::Manual,
            application: "0.4.0".into(),
            created_at: "2026-11-25T14:30:00Z".into(),
            configuration_schema_version: 2,
            database_schema_version: 19,
            database_engine: "sqlite".into(),
            entries: vec![
                Entry {
                    name: CONFIGURATION_ENTRY,
                    size: 10,
                    sha256: "a".repeat(64),
                },
                Entry {
                    name: DATABASE_ENTRY,
                    size: 20,
                    sha256: "b".repeat(64),
                },
            ],
        }
    }

    #[test]
    fn a_manifest_reads_back_what_was_written() {
        let manifest = sample();
        assert_eq!(Manifest::parse(&manifest.to_bytes()), Ok(manifest));
    }

    #[test]
    fn every_field_is_checked() {
        let good: Value = serde_json::from_slice(&sample().to_bytes()).unwrap();
        let cases: Vec<(&str, Value, ManifestError)> = vec![
            ("format", json!("zip"), ManifestError::Invalid("format")),
            ("formatVersion", json!(2), ManifestError::Newer(2)),
            (
                "formatVersion",
                json!(0),
                ManifestError::Invalid("formatVersion"),
            ),
            ("kind", json!("other"), ManifestError::Invalid("kind")),
            (
                "application",
                json!("x".repeat(65)),
                ManifestError::Invalid("application"),
            ),
            (
                "createdAt",
                json!("a\nb"),
                ManifestError::Invalid("createdAt"),
            ),
            (
                "databaseEngine",
                json!("oracle"),
                ManifestError::Invalid("databaseEngine"),
            ),
            (
                "databaseSchemaVersion",
                json!(0),
                ManifestError::Invalid("databaseSchemaVersion"),
            ),
            (
                "configurationSchemaVersion",
                json!("2"),
                ManifestError::Invalid("configurationSchemaVersion"),
            ),
            ("entries", json!([]), ManifestError::Invalid("entries")),
            (
                "entries",
                json!([{"name": "../x", "size": 1, "sha256": "a".repeat(64)}, {"name": "database.jsonl", "size": 1, "sha256": "a".repeat(64)}]),
                ManifestError::Invalid("entries"),
            ),
            (
                "entries",
                json!([{"name": "configuration.json", "size": 1, "sha256": "A".repeat(64)}, {"name": "database.jsonl", "size": 1, "sha256": "a".repeat(64)}]),
                ManifestError::Invalid("entries"),
            ),
        ];
        for (key, value, expected) in cases {
            let mut bad = good.clone();
            bad[key] = value;
            assert_eq!(
                Manifest::parse(&serde_json::to_vec(&bad).unwrap()),
                Err(expected),
                "{key}"
            );
        }
        assert_eq!(
            Manifest::parse(b"[]"),
            Err(ManifestError::Invalid("manifest"))
        );
    }
}
