// SPDX-License-Identifier: GPL-3.0-or-later

//! Versioned migrations (task 154): numbered from 1, embedded in the binary, one SQL file per
//! backend (`migrations/<backend>/NNNN_name.sql`), each applied in its own transaction and recorded
//! with a checksum in `schema_migrations`. Forward only; a released migration is never edited (its
//! checksum would no longer match, which the store reports as `storage.database_migration_altered`).

use std::fmt::Write as _;
use std::time::SystemTime;

use sha2::{Digest, Sha256};

use super::contract::{BackendKind, Session, query, transaction};
use super::error::DbError;
use super::value::DbValue;

/// Table of the migration bookkeeping (created by migration 1).
pub const BOOKKEEPING_TABLE: &str = "schema_migrations";

/// One migration: its backend-neutral identity and its script for each implemented backend.
#[derive(Debug, Clone, Copy)]
pub struct Migration {
    /// Number, from 1, without gaps.
    pub number: u32,
    /// Name, a portable identifier.
    pub name: &'static str,
    /// The script of each backend.
    pub scripts: &'static [(BackendKind, &'static str)],
}

impl Migration {
    /// The script of a backend.
    #[must_use]
    pub fn script(&self, kind: BackendKind) -> Option<&'static str> {
        self.scripts
            .iter()
            .find(|(backend, _)| *backend == kind)
            .map(|(_, script)| *script)
    }

    /// SHA-256 of the script of a backend, in lowercase hexadecimal, line endings normalized.
    #[must_use]
    pub fn checksum(&self, kind: BackendKind) -> Option<String> {
        self.script(kind).map(checksum)
    }
}

/// SHA-256 of a script with `\r\n` read as `\n`, so a checkout that converts line endings keeps
/// the same checksum.
#[must_use]
pub fn checksum(script: &str) -> String {
    let digest = Sha256::digest(script.replace("\r\n", "\n").as_bytes());
    let mut text = String::with_capacity(64);
    for byte in digest {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

/// The backends that exist in this version: every migration has a script for each of them.
pub const IMPLEMENTED: &[BackendKind] = &[BackendKind::Sqlite];

/// The migrations of this version, in order.
pub const MIGRATIONS: &[Migration] = &[
    Migration {
        number: 1,
        name: "baseline",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("migrations/sqlite/0001_baseline.sql"),
        )],
    },
    Migration {
        number: 2,
        name: "stored_files",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("migrations/sqlite/0002_stored_files.sql"),
        )],
    },
    Migration {
        number: 3,
        name: "product_index",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("migrations/sqlite/0003_product_index.sql"),
        )],
    },
    Migration {
        number: 4,
        name: "rendition_access",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("migrations/sqlite/0004_rendition_access.sql"),
        )],
    },
    Migration {
        number: 5,
        name: "product_metadata_history",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("migrations/sqlite/0005_product_metadata_history.sql"),
        )],
    },
    Migration {
        number: 6,
        name: "receptions",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("migrations/sqlite/0006_receptions.sql"),
        )],
    },
    Migration {
        number: 7,
        name: "retention",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("migrations/sqlite/0007_retention.sql"),
        )],
    },
    Migration {
        number: 8,
        name: "compaction",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("migrations/sqlite/0008_compaction.sql"),
        )],
    },
    Migration {
        number: 9,
        name: "quality_history",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("migrations/sqlite/0009_quality_history.sql"),
        )],
    },
    Migration {
        number: 10,
        name: "processing_history",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("migrations/sqlite/0010_processing_history.sql"),
        )],
    },
    Migration {
        number: 11,
        name: "product_rule",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("migrations/sqlite/0011_product_rule.sql"),
        )],
    },
    Migration {
        number: 12,
        name: "alignment_log",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("migrations/sqlite/0012_alignment_log.sql"),
        )],
    },
    Migration {
        number: 13,
        name: "alignment_gain",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("migrations/sqlite/0013_alignment_gain.sql"),
        )],
    },
    Migration {
        number: 14,
        name: "reception_setting_changes",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("migrations/sqlite/0014_reception_setting_changes.sql"),
        )],
    },
    Migration {
        number: 15,
        name: "orbital_elements",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("migrations/sqlite/0015_orbital_elements.sql"),
        )],
    },
    Migration {
        number: 16,
        name: "alignment_assistant",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("migrations/sqlite/0016_alignment_assistant.sql"),
        )],
    },
    Migration {
        number: 17,
        name: "product_title",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("migrations/sqlite/0017_product_title.sql"),
        )],
    },
    Migration {
        number: 18,
        name: "reception_pass",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("migrations/sqlite/0018_reception_pass.sql"),
        )],
    },
    Migration {
        number: 19,
        name: "reception_link_summary",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("migrations/sqlite/0019_reception_link_summary.sql"),
        )],
    },
    Migration {
        number: 20,
        name: "recovery",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("migrations/sqlite/0020_recovery.sql"),
        )],
    },
    Migration {
        number: 21,
        name: "reduction",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("migrations/sqlite/0021_reduction.sql"),
        )],
    },
    Migration {
        number: 22,
        name: "bulletins",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("migrations/sqlite/0022_bulletins.sql"),
        )],
    },
    Migration {
        number: 23,
        name: "alerts",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("migrations/sqlite/0023_alerts.sql"),
        )],
    },
    Migration {
        number: 24,
        name: "text_search_filters",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("migrations/sqlite/0024_text_search_filters.sql"),
        )],
    },
    Migration {
        number: 25,
        name: "user_ui_preferences",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("migrations/sqlite/0025_user_ui_preferences.sql"),
        )],
    },
];

/// The migrations of the credential store (`auth.sqlite`, task 116, ADR-015), a separate set
/// with its own numbering: the credential database is never mixed with the metadata.
pub const CREDENTIAL_MIGRATIONS: &[Migration] = &[
    Migration {
        number: 1,
        name: "credentials",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("credential_migrations/sqlite/0001_credentials.sql"),
        )],
    },
    Migration {
        number: 2,
        name: "session_lifecycle",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("credential_migrations/sqlite/0002_session_lifecycle.sql"),
        )],
    },
    Migration {
        number: 3,
        name: "must_change_password",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("credential_migrations/sqlite/0003_must_change_password.sql"),
        )],
    },
    Migration {
        number: 4,
        name: "secrets",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("credential_migrations/sqlite/0004_secrets.sql"),
        )],
    },
    Migration {
        number: 5,
        name: "api_tokens",
        scripts: &[(
            BackendKind::Sqlite,
            include_str!("credential_migrations/sqlite/0005_api_tokens.sql"),
        )],
    },
];

/// The migrations of the text index store (`text-index.sqlite`, task 376), a separate set with
/// its own numbering: the searchable copy of the received text is never mixed with the metadata.
pub const TEXT_INDEX_MIGRATIONS: &[Migration] = &[Migration {
    number: 1,
    name: "text_index",
    scripts: &[(
        BackendKind::Sqlite,
        include_str!("text_index_migrations/sqlite/0001_text_index.sql"),
    )],
}];

/// Newest schema version this application knows.
#[must_use]
pub fn latest() -> u32 {
    MIGRATIONS.last().map_or(0, |m| m.number)
}

/// Checks a migration set: numbered 1, 2, 3… without gaps, portable names, and a script for every
/// implemented backend and for no other. Returns every problem.
pub fn check_sets(
    migrations: &[Migration],
    implemented: &[BackendKind],
) -> Result<(), Vec<String>> {
    let mut problems = Vec::new();
    for (index, migration) in migrations.iter().enumerate() {
        let expected = u32::try_from(index + 1).unwrap_or(u32::MAX);
        if migration.number != expected {
            problems.push(format!(
                "migration {} is numbered {}, expected {expected}",
                migration.name, migration.number
            ));
        }
        if !super::contract::is_portable_identifier(migration.name) {
            problems.push(format!(
                "migration {} has an invalid name",
                migration.number
            ));
        }
        for backend in implemented {
            if migration.script(*backend).is_none() {
                problems.push(format!(
                    "migration {} ({}) has no script for {}",
                    migration.number,
                    migration.name,
                    backend.name()
                ));
            }
        }
        for (backend, _) in migration.scripts {
            if !implemented.contains(backend) {
                problems.push(format!(
                    "migration {} has a script for {}, which is not implemented",
                    migration.number,
                    backend.name()
                ));
            }
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// A row of the bookkeeping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    /// Version.
    pub number: u32,
    /// Name recorded.
    pub name: String,
    /// Checksum recorded.
    pub checksum: String,
}

/// The migrations recorded in a store, in order (none for an empty store).
pub fn applied(session: &mut dyn Session) -> Result<Vec<Applied>, DbError> {
    if !session.tables()?.iter().any(|t| t == BOOKKEEPING_TABLE) {
        return Ok(Vec::new());
    }
    let rows = query(
        session,
        "SELECT version, name, checksum FROM schema_migrations ORDER BY version",
        &[],
    )?;
    rows.rows
        .iter()
        .map(|row| match row.as_slice() {
            [
                DbValue::Integer(number),
                DbValue::Text(name),
                DbValue::Text(checksum),
            ] => Ok(Applied {
                number: u32::try_from(*number).map_err(|_| DbError::Corrupt)?,
                name: name.clone(),
                checksum: checksum.clone(),
            }),
            _ => Err(DbError::Corrupt),
        })
        .collect()
}

/// The schema version of a store from its bookkeeping, checked against `migrations`: a version
/// above the newest known is [`DbError::Newer`]; a known migration recorded with another name or
/// checksum is [`DbError::MigrationAltered`]; a gap is [`DbError::Corrupt`].
pub fn verify(
    applied: &[Applied],
    migrations: &[Migration],
    kind: BackendKind,
) -> Result<u32, DbError> {
    let supported = migrations.last().map_or(0, |m| m.number);
    let found = applied.last().map_or(0, |a| a.number);
    if found > supported {
        return Err(DbError::Newer { found, supported });
    }
    for (index, record) in applied.iter().enumerate() {
        if usize::try_from(record.number).ok() != Some(index + 1) {
            return Err(DbError::Corrupt);
        }
        let known = migrations
            .iter()
            .find(|m| m.number == record.number)
            .ok_or(DbError::Corrupt)?;
        if known.name != record.name || known.checksum(kind).as_deref() != Some(&record.checksum) {
            return Err(DbError::MigrationAltered {
                number: record.number,
            });
        }
    }
    Ok(found)
}

/// Applies the migrations above `from`, each in its own transaction with its bookkeeping row.
/// Stops at the first failure, which is rolled back: the store stays at the last version applied.
/// Returns the version reached.
pub fn apply(
    session: &mut dyn Session,
    migrations: &[Migration],
    from: u32,
    app_version: &str,
) -> Result<u32, DbError> {
    let kind = session.kind();
    let mut version = from;
    for migration in migrations.iter().filter(|m| m.number > from) {
        let number = migration.number;
        let script = migration
            .script(kind)
            .ok_or(DbError::MigrationFailed { number })?;
        transaction(session, |session| {
            session.execute_script(script)?;
            session.execute(
                "INSERT INTO schema_migrations (version, name, checksum, applied_at, app_version) \
                 VALUES (?, ?, ?, ?, ?)",
                &[
                    DbValue::Integer(i64::from(number)),
                    DbValue::text(migration.name),
                    DbValue::Text(checksum(script)),
                    DbValue::from_time(SystemTime::now()),
                    DbValue::text(app_version),
                ],
            )?;
            Ok(())
        })
        .map_err(|_| DbError::MigrationFailed { number })?;
        version = number;
    }
    Ok(version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_migrations_of_this_version_are_complete_for_every_implemented_backend() {
        assert_eq!(check_sets(MIGRATIONS, IMPLEMENTED), Ok(()));
        assert_eq!(latest(), 25);
    }

    /// A registered second backend without its script fails the check.
    #[test]
    fn a_migration_missing_for_a_registered_backend_fails_the_check() {
        const SET: &[Migration] = &[
            Migration {
                number: 1,
                name: "baseline",
                scripts: &[
                    (BackendKind::Sqlite, "CREATE TABLE a (x INTEGER);"),
                    (BackendKind::Postgresql, "CREATE TABLE a (x BIGINT);"),
                ],
            },
            Migration {
                number: 2,
                name: "second",
                scripts: &[(BackendKind::Sqlite, "CREATE TABLE b (x INTEGER);")],
            },
        ];
        let both = [BackendKind::Sqlite, BackendKind::Postgresql];
        let problems = check_sets(SET, &both).unwrap_err();
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("migration 2") && problems[0].contains("postgresql"));
        // A script for a backend that is not registered is also refused.
        let problems = check_sets(SET, &[BackendKind::Sqlite]).unwrap_err();
        assert!(problems[0].contains("not implemented"));
    }

    #[test]
    fn numbering_gaps_and_bad_names_are_refused() {
        const SET: &[Migration] = &[Migration {
            number: 2,
            name: "Bad-Name",
            scripts: &[(BackendKind::Sqlite, "")],
        }];
        assert_eq!(
            check_sets(SET, &[BackendKind::Sqlite]).unwrap_err().len(),
            2
        );
    }

    /// The files on disk are exactly the registered scripts: a file nobody registered, or a
    /// registered script without its file, fails.
    #[test]
    fn the_migration_files_on_disk_match_the_registry() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/db/migrations");
        let mut on_disk = Vec::new();
        for backend in std::fs::read_dir(&root).unwrap() {
            let backend = backend.unwrap();
            for file in std::fs::read_dir(backend.path()).unwrap() {
                let name = file.unwrap().file_name().to_string_lossy().into_owned();
                on_disk.push(format!("{}/{name}", backend.file_name().to_string_lossy()));
            }
        }
        on_disk.sort();
        let mut registered: Vec<String> = MIGRATIONS
            .iter()
            .flat_map(|m| {
                m.scripts.iter().map(move |(backend, _)| {
                    format!("{}/{:04}_{}.sql", backend.name(), m.number, m.name)
                })
            })
            .collect();
        registered.sort();
        assert_eq!(on_disk, registered);
    }

    /// The credential set is complete, numbered from 1, and its files are exactly the registered
    /// scripts, in their own directory (never mixed with the metadata migrations).
    #[test]
    fn the_credential_migrations_are_complete_and_match_their_files() {
        assert_eq!(check_sets(CREDENTIAL_MIGRATIONS, IMPLEMENTED), Ok(()));
        assert_eq!(check_sets(TEXT_INDEX_MIGRATIONS, IMPLEMENTED), Ok(()));
        let root =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/db/credential_migrations");
        let mut on_disk = Vec::new();
        for backend in std::fs::read_dir(&root).unwrap() {
            let backend = backend.unwrap();
            for file in std::fs::read_dir(backend.path()).unwrap() {
                let name = file.unwrap().file_name().to_string_lossy().into_owned();
                on_disk.push(format!("{}/{name}", backend.file_name().to_string_lossy()));
            }
        }
        on_disk.sort();
        let mut registered: Vec<String> = CREDENTIAL_MIGRATIONS
            .iter()
            .flat_map(|m| {
                m.scripts.iter().map(move |(backend, _)| {
                    format!("{}/{:04}_{}.sql", backend.name(), m.number, m.name)
                })
            })
            .collect();
        registered.sort();
        assert_eq!(on_disk, registered);
    }

    #[test]
    fn checksums_ignore_line_ending_conversion() {
        assert_eq!(checksum("a\r\nb\n"), checksum("a\nb\n"));
        assert_ne!(checksum("a"), checksum("b"));
        assert_eq!(checksum("").len(), 64);
    }

    #[test]
    fn verification_detects_newer_altered_and_gapped_bookkeeping() {
        let record = |number: u32, checksum: String| Applied {
            number,
            name: "baseline".into(),
            checksum,
        };
        let good = MIGRATIONS[0].checksum(BackendKind::Sqlite).unwrap();
        assert_eq!(
            verify(&[record(1, good.clone())], MIGRATIONS, BackendKind::Sqlite),
            Ok(1)
        );
        assert_eq!(verify(&[], MIGRATIONS, BackendKind::Sqlite), Ok(0));
        assert_eq!(
            verify(
                &[record(1, "0".repeat(64))],
                MIGRATIONS,
                BackendKind::Sqlite
            ),
            Err(DbError::MigrationAltered { number: 1 })
        );
        assert_eq!(
            verify(
                &[record(1, good.clone()), record(2, good.clone())],
                &MIGRATIONS[..1],
                BackendKind::Sqlite
            ),
            Err(DbError::Newer {
                found: 2,
                supported: 1
            })
        );
        let two = [
            MIGRATIONS[0],
            Migration {
                number: 2,
                ..MIGRATIONS[0]
            },
        ];
        assert_eq!(
            verify(&[record(2, good)], &two, BackendKind::Sqlite),
            Err(DbError::Corrupt)
        );
    }
}
