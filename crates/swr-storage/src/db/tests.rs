// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the database store (task 154): creation, migrations from every earlier version,
//! refusal of a newer or altered store, damaged files, integrity, concurrency, snapshots, the
//! conformance suite on SQLite, and the server behaviors with a fake backend.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use swr_core::{EventBus, StandardState, Subscription, ThreadManager};

use super::backends::SqliteBackend;
use super::contract::{Backend, BackendKind, Purpose, Session, insert_many, query, transaction};
use super::migrations::{MIGRATIONS, Migration};
use super::store::{ConnectionState, Database, DatabaseEvent, DatabaseOptions, SnapshotForm};
use super::{DbError, DbValue, conformance};

/// The migrations of this version plus a test table, as a later version would add one.
const WITH_ITEMS: &[Migration] = &[
    MIGRATIONS[0],
    MIGRATIONS[1],
    MIGRATIONS[2],
    MIGRATIONS[3],
    MIGRATIONS[4],
    MIGRATIONS[5],
    MIGRATIONS[6],
    MIGRATIONS[7],
    MIGRATIONS[8],
    MIGRATIONS[9],
    MIGRATIONS[10],
    MIGRATIONS[11],
    MIGRATIONS[12],
    MIGRATIONS[13],
    MIGRATIONS[14],
    MIGRATIONS[15],
    MIGRATIONS[16],
    MIGRATIONS[17],
    MIGRATIONS[18],
    MIGRATIONS[19],
    MIGRATIONS[20],
    MIGRATIONS[21],
    MIGRATIONS[22],
    MIGRATIONS[23],
    MIGRATIONS[24],
    Migration {
        number: 26,
        name: "test_items",
        scripts: &[(
            BackendKind::Sqlite,
            "CREATE TABLE test_items (id INTEGER NOT NULL PRIMARY KEY, name TEXT NOT NULL, \
             at INTEGER NOT NULL); CREATE INDEX test_items_name ON test_items (name);",
        )],
    },
];

/// A third migration that fails half-way (its first statement succeeds).
const FAILING: &[Migration] = &[
    WITH_ITEMS[0],
    WITH_ITEMS[1],
    WITH_ITEMS[2],
    WITH_ITEMS[3],
    WITH_ITEMS[4],
    WITH_ITEMS[5],
    WITH_ITEMS[6],
    WITH_ITEMS[7],
    WITH_ITEMS[8],
    WITH_ITEMS[9],
    WITH_ITEMS[10],
    WITH_ITEMS[11],
    WITH_ITEMS[12],
    WITH_ITEMS[13],
    WITH_ITEMS[14],
    WITH_ITEMS[15],
    WITH_ITEMS[16],
    WITH_ITEMS[17],
    WITH_ITEMS[18],
    WITH_ITEMS[19],
    WITH_ITEMS[20],
    WITH_ITEMS[21],
    WITH_ITEMS[22],
    WITH_ITEMS[23],
    WITH_ITEMS[24],
    WITH_ITEMS[25],
    Migration {
        number: 27,
        name: "broken",
        scripts: &[(
            BackendKind::Sqlite,
            "CREATE TABLE test_extra (id INTEGER NOT NULL PRIMARY KEY); SELECT * FROM missing_table;",
        )],
    },
];

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
}

struct Store {
    database: Database,
    events: Subscription<DatabaseEvent>,
    threads: ThreadManager,
}

impl Store {
    fn drain(&self) -> Vec<DatabaseEvent> {
        let mut found = Vec::new();
        while let Some(delivery) = self.events.try_recv() {
            found.push(delivery.event);
        }
        found
    }

    fn close(&self) {
        assert!(self.database.shutdown(Duration::from_secs(5)));
    }
}

fn options() -> DatabaseOptions {
    DatabaseOptions {
        app_version: "test-1".into(),
        ..DatabaseOptions::default()
    }
}

fn open_backend(backend: Arc<dyn Backend>, set: &[Migration], options: DatabaseOptions) -> Store {
    let threads = ThreadManager::new();
    let bus = EventBus::new();
    let events = bus.subscribe(64);
    let database = Database::open_with(backend, options, set, &threads, bus);
    Store {
        database,
        events,
        threads,
    }
}

fn open(path: &Path, set: &[Migration]) -> Store {
    open_backend(Arc::new(SqliteBackend::new(path)), set, options())
}

fn insert_items(store: &Store, rt: &tokio::runtime::Runtime, first: i64, count: i64) {
    rt.block_on(store.database.write(move |s| {
        let rows: Vec<Vec<DbValue>> = (first..first + count)
            .map(|i| {
                vec![
                    DbValue::Integer(i),
                    DbValue::Text(format!("item {i}")),
                    DbValue::Integer(i * 10),
                ]
            })
            .collect();
        transaction(s, |s| {
            insert_many(s, "test_items", &["id", "name", "at"], &rows)
        })
    }))
    .unwrap();
}

fn item_count(store: &Store, rt: &tokio::runtime::Runtime) -> i64 {
    rt.block_on(store.database.read(|s| {
        let rows = query(s, "SELECT count(*) FROM test_items", &[])?;
        rows.rows[0][0].as_i64().ok_or(DbError::Failed)
    }))
    .unwrap()
}

#[test]
fn the_conformance_suite_passes_on_sqlite() {
    let dir = tempfile::tempdir().unwrap();
    let failures = conformance::run(&SqliteBackend::new(dir.path().join("conformance.sqlite")));
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one assertion for each applied migration"
)]
fn a_fresh_store_applies_every_migration_and_records_the_version() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("metadata.sqlite");
    let store = open(&path, MIGRATIONS);
    assert_eq!(store.database.state(), StandardState::Running);
    let info = store.database.info();
    assert_eq!(info.backend, BackendKind::Sqlite);
    assert_eq!(info.connection, ConnectionState::Connected);
    assert_eq!(info.schema_version, Some(25));
    assert_eq!(info.latest_schema_version, 25);
    assert!(
        info.engine_version
            .as_deref()
            .unwrap()
            .starts_with("SQLite 3.")
    );
    assert!(info.size_bytes.unwrap() > 0);
    assert_eq!(info.latency, None);
    assert_eq!(
        store.drain(),
        [
            DatabaseEvent::Migrated { from: 0, to: 25 },
            DatabaseEvent::Opened {
                backend: BackendKind::Sqlite,
                schema_version: 25,
                created: true
            }
        ]
    );
    let rt = runtime();
    let (applied, info_row) = rt
        .block_on(store.database.read(|s| {
            let applied = query(
                s,
                "SELECT version, name, app_version FROM schema_migrations",
                &[],
            )?;
            let info = query(
                s,
                "SELECT created_by, opened_by, in_use FROM store_info",
                &[],
            )?;
            Ok((applied.rows, info.rows))
        }))
        .unwrap();
    assert_eq!(
        applied,
        [
            vec![
                DbValue::Integer(1),
                DbValue::text("baseline"),
                DbValue::text("test-1")
            ],
            vec![
                DbValue::Integer(2),
                DbValue::text("stored_files"),
                DbValue::text("test-1")
            ],
            vec![
                DbValue::Integer(3),
                DbValue::text("product_index"),
                DbValue::text("test-1")
            ],
            vec![
                DbValue::Integer(4),
                DbValue::text("rendition_access"),
                DbValue::text("test-1")
            ],
            vec![
                DbValue::Integer(5),
                DbValue::text("product_metadata_history"),
                DbValue::text("test-1")
            ],
            vec![
                DbValue::Integer(6),
                DbValue::text("receptions"),
                DbValue::text("test-1")
            ],
            vec![
                DbValue::Integer(7),
                DbValue::text("retention"),
                DbValue::text("test-1")
            ],
            vec![
                DbValue::Integer(8),
                DbValue::text("compaction"),
                DbValue::text("test-1")
            ],
            vec![
                DbValue::Integer(9),
                DbValue::text("quality_history"),
                DbValue::text("test-1")
            ],
            vec![
                DbValue::Integer(10),
                DbValue::text("processing_history"),
                DbValue::text("test-1")
            ],
            vec![
                DbValue::Integer(11),
                DbValue::text("product_rule"),
                DbValue::text("test-1")
            ],
            vec![
                DbValue::Integer(12),
                DbValue::text("alignment_log"),
                DbValue::text("test-1")
            ],
            vec![
                DbValue::Integer(13),
                DbValue::text("alignment_gain"),
                DbValue::text("test-1")
            ],
            vec![
                DbValue::Integer(14),
                DbValue::text("reception_setting_changes"),
                DbValue::text("test-1")
            ],
            vec![
                DbValue::Integer(15),
                DbValue::text("orbital_elements"),
                DbValue::text("test-1")
            ],
            vec![
                DbValue::Integer(16),
                DbValue::text("alignment_assistant"),
                DbValue::text("test-1")
            ],
            vec![
                DbValue::Integer(17),
                DbValue::text("product_title"),
                DbValue::text("test-1")
            ],
            vec![
                DbValue::Integer(18),
                DbValue::text("reception_pass"),
                DbValue::text("test-1")
            ],
            vec![
                DbValue::Integer(19),
                DbValue::text("reception_link_summary"),
                DbValue::text("test-1")
            ],
            vec![
                DbValue::Integer(20),
                DbValue::text("recovery"),
                DbValue::text("test-1")
            ],
            vec![
                DbValue::Integer(21),
                DbValue::text("reduction"),
                DbValue::text("test-1")
            ],
            vec![
                DbValue::Integer(22),
                DbValue::text("bulletins"),
                DbValue::text("test-1")
            ],
            vec![
                DbValue::Integer(23),
                DbValue::text("alerts"),
                DbValue::text("test-1")
            ],
            vec![
                DbValue::Integer(24),
                DbValue::text("text_search_filters"),
                DbValue::text("test-1")
            ],
            vec![
                DbValue::Integer(25),
                DbValue::text("user_ui_preferences"),
                DbValue::text("test-1")
            ]
        ]
    );
    assert_eq!(
        info_row,
        [vec![
            DbValue::text("test-1"),
            DbValue::text("test-1"),
            DbValue::Integer(1)
        ]]
    );
    store.close();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    // A clean close is recorded, and the next open neither migrates nor checks integrity.
    let again = open(&path, MIGRATIONS);
    assert_eq!(
        again.drain(),
        [DatabaseEvent::Opened {
            backend: BackendKind::Sqlite,
            schema_version: 25,
            created: false
        }]
    );
    again.close();
}

/// The committed fixture of every released schema version upgrades to the current one; so does
/// each earlier version built here with a later migration set.
#[test]
fn every_earlier_version_upgrades_to_the_current_one() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/db/sqlite");
    let mut released: Vec<PathBuf> = fs::read_dir(&fixtures)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "sqlite"))
        .collect();
    released.sort();
    assert_eq!(
        released.len(),
        MIGRATIONS.len(),
        "one fixture per released version"
    );
    for fixture in released {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("metadata.sqlite");
        fs::copy(&fixture, &path).unwrap();
        let store = open(&path, WITH_ITEMS);
        assert_eq!(
            store.database.state(),
            StandardState::Running,
            "{}",
            fixture.display()
        );
        assert_eq!(store.database.info().schema_version, Some(26));
        let rt = runtime();
        insert_items(&store, &rt, 1, 3);
        assert_eq!(item_count(&store, &rt), 3);
        store.close();
        // The verified backup taken before migrating stays in `backups`, except for a new store.
        let kept = backups(dir.path());
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert!(kept[0].contains("-to-v26-"), "{kept:?}");
    }
    for from in 0..WITH_ITEMS.len() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("metadata.sqlite");
        if from > 0 {
            open(&path, &WITH_ITEMS[..from]).close();
        }
        let store = open(&path, WITH_ITEMS);
        assert_eq!(
            store.database.info().schema_version,
            Some(26),
            "from {from}"
        );
        store.close();
    }
}

#[test]
fn a_failing_migration_rolls_back_and_keeps_the_previous_version_and_a_copy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("metadata.sqlite");
    let first = open(&path, WITH_ITEMS);
    let rt = runtime();
    insert_items(&first, &rt, 1, 5);
    first.close();
    let store = open(&path, FAILING);
    let StandardState::Error(reason) = store.database.state() else {
        panic!("expected Error, got {:?}", store.database.state());
    };
    assert_eq!(reason.code(), "storage.database_migration_failed");
    assert_eq!(store.database.info().schema_version, Some(26));
    let events = store.drain();
    let kept = events
        .iter()
        .find_map(|e| match e {
            DatabaseEvent::MigrationFailed {
                number: 27,
                kept_copy,
            } => kept_copy.clone(),
            _ => None,
        })
        .unwrap();
    assert!(dir.path().join("backups").join(&kept).is_file());
    assert_eq!(
        rt.block_on(store.database.read(|_| Ok(()))),
        Err(DbError::Unavailable)
    );
    store.close();
    // The half-applied migration left nothing: the store opens at version 26 with its rows.
    let back = open(&path, WITH_ITEMS);
    assert_eq!(back.database.state(), StandardState::Running);
    assert_eq!(item_count(&back, &rt), 5);
    let tables = rt.block_on(back.database.read(|s| s.tables())).unwrap();
    assert!(!tables.iter().any(|t| t == "test_extra"), "{tables:?}");
    back.close();
}

/// Names of the pre-migration backups of `dir`, sorted.
fn backups(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(dir.join("backups"))
        .map(|entries| {
            entries
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    found
}

#[test]
fn a_migration_keeps_a_verified_backup_that_the_older_code_opens() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("metadata.sqlite");
    let old = open(&path, &WITH_ITEMS[..25]);
    old.close();
    let store = open(&path, WITH_ITEMS);
    assert_eq!(store.database.info().schema_version, Some(26));
    let events = store.drain();
    store.close();
    let kept = backups(dir.path());
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert!(
        kept[0].starts_with("metadata.sqlite.before-v25-to-v26-"),
        "{kept:?}"
    );
    assert!(events.iter().any(|e| matches!(
        e,
        DatabaseEvent::MigrationBackup { from: 25, to: 26, bytes, .. } if *bytes > 0
    )));
    // Rollback: the backup in place of the file starts under the older code schema.
    // The journal files of the newer store go with it.
    for journal in ["metadata.sqlite-wal", "metadata.sqlite-shm"] {
        let _ = fs::remove_file(dir.path().join(journal));
    }
    fs::copy(dir.path().join("backups").join(&kept[0]), &path).unwrap();
    let back = open(&path, &WITH_ITEMS[..25]);
    assert_eq!(back.database.state(), StandardState::Running);
    assert_eq!(back.database.info().schema_version, Some(25));
    back.close();
}

#[test]
fn no_backup_is_taken_without_a_migration_or_for_a_new_store() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("metadata.sqlite");
    open(&path, WITH_ITEMS).close();
    assert!(backups(dir.path()).is_empty());
    open(&path, WITH_ITEMS).close();
    assert!(backups(dir.path()).is_empty());
}

#[test]
fn a_failed_backup_stops_the_migration_and_leaves_the_store_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("metadata.sqlite");
    open(&path, &WITH_ITEMS[..25]).close();
    // A file where the folder must be: the backup cannot be made.
    fs::write(dir.path().join("backups"), b"x").unwrap();
    let store = open(&path, WITH_ITEMS);
    assert!(matches!(store.database.state(), StandardState::Error(_)));
    assert_eq!(store.database.info().schema_version, None);
    store.close();
    fs::remove_file(dir.path().join("backups")).unwrap();
    let again = open(&path, &WITH_ITEMS[..25]);
    assert_eq!(again.database.info().schema_version, Some(25));
    again.close();
}

#[test]
fn too_little_free_space_refuses_the_migration() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("metadata.sqlite");
    open(&path, &WITH_ITEMS[..25]).close();
    let low = DatabaseOptions {
        free_space: Some(Arc::new(|_: &Path| Some(10))),
        ..options()
    };
    let store = open_backend(Arc::new(SqliteBackend::new(&path)), WITH_ITEMS, low);
    assert!(matches!(store.database.state(), StandardState::Error(_)));
    store.close();
    assert!(backups(dir.path()).is_empty());
    let enough = DatabaseOptions {
        free_space: Some(Arc::new(|_: &Path| Some(u64::MAX))),
        ..options()
    };
    let store = open_backend(Arc::new(SqliteBackend::new(&path)), WITH_ITEMS, enough);
    assert_eq!(store.database.info().schema_version, Some(26));
    store.close();
    assert_eq!(backups(dir.path()).len(), 1);
}

#[test]
fn only_the_newest_backups_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("metadata.sqlite");
    let folder = dir.path().join("backups");
    fs::create_dir_all(&folder).unwrap();
    for stamp in [
        "20260101T000000Z",
        "20260102T000000Z",
        "20260103T000000Z",
        "20260104T000000Z",
    ] {
        fs::write(
            folder.join(format!("metadata.sqlite.before-v1-to-v2-{stamp}")),
            b"x",
        )
        .unwrap();
    }
    fs::write(
        folder.join("other.sqlite.before-v1-to-v2-20250101T000000Z"),
        b"x",
    )
    .unwrap();
    SqliteBackend::new(&path).prune_pre_migration_copies(2);
    let kept = backups(dir.path());
    assert_eq!(
        kept,
        [
            "metadata.sqlite.before-v1-to-v2-20260103T000000Z",
            "metadata.sqlite.before-v1-to-v2-20260104T000000Z",
            "other.sqlite.before-v1-to-v2-20250101T000000Z"
        ]
    );
    // Never fewer than one.
    SqliteBackend::new(&path).prune_pre_migration_copies(0);
    assert_eq!(backups(dir.path()).len(), 2);
}

#[test]
fn a_newer_store_is_refused_without_any_change() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("metadata.sqlite");
    open(&path, WITH_ITEMS).close();
    let before = fs::read(&path).unwrap();
    let store = open(&path, MIGRATIONS);
    let StandardState::Error(reason) = store.database.state() else {
        panic!("expected Error");
    };
    assert_eq!(reason.code(), "storage.database_newer");
    assert_eq!(store.database.info().connection, ConnectionState::Closed);
    assert_eq!(
        store.drain(),
        [DatabaseEvent::Refused {
            code: "storage.database_newer"
        }]
    );
    store.close();
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn an_edited_migration_is_reported_and_the_store_left_alone() {
    const EDITED: &[Migration] = &[
        Migration {
            number: 1,
            name: "baseline",
            scripts: &[(
                BackendKind::Sqlite,
                "CREATE TABLE schema_migrations (version INTEGER);",
            )],
        },
        MIGRATIONS[1],
        MIGRATIONS[2],
        MIGRATIONS[3],
        MIGRATIONS[4],
        MIGRATIONS[5],
        MIGRATIONS[6],
        MIGRATIONS[7],
        MIGRATIONS[8],
        MIGRATIONS[9],
        MIGRATIONS[10],
        MIGRATIONS[11],
        MIGRATIONS[12],
        MIGRATIONS[13],
        MIGRATIONS[14],
        MIGRATIONS[15],
        MIGRATIONS[16],
        MIGRATIONS[17],
        MIGRATIONS[18],
        MIGRATIONS[19],
        MIGRATIONS[20],
        MIGRATIONS[21],
        MIGRATIONS[22],
        MIGRATIONS[23],
        MIGRATIONS[24],
    ];
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("metadata.sqlite");
    open(&path, MIGRATIONS).close();
    let before = fs::read(&path).unwrap();
    let store = open(&path, EDITED);
    let StandardState::Error(reason) = store.database.state() else {
        panic!("expected Error");
    };
    assert_eq!(reason.code(), "storage.database_migration_altered");
    store.close();
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn a_file_that_is_not_a_database_is_kept_and_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("metadata.sqlite");
    fs::write(&path, b"this is not a database, and it must not be deleted").unwrap();
    let store = open(&path, MIGRATIONS);
    let StandardState::Warning(reason) = store.database.state() else {
        panic!("expected Warning, got {:?}", store.database.state());
    };
    assert_eq!(reason.code(), "storage.database_corrupt");
    let preserved = store
        .drain()
        .into_iter()
        .find_map(|e| match e {
            DatabaseEvent::DamagedPreserved { preserved_as } => Some(preserved_as),
            _ => None,
        })
        .unwrap();
    assert!(preserved.starts_with("metadata.sqlite.damaged-"));
    assert_eq!(
        fs::read(dir.path().join(&preserved)).unwrap(),
        b"this is not a database, and it must not be deleted"
    );
    let rt = runtime();
    assert!(rt.block_on(store.database.check_integrity()).unwrap().ok);
    store.close();
}

/// Overwrites a page in the middle of a store with garbage: the header stays valid, so only the
/// integrity check finds it.
fn damage(path: &Path) {
    let mut bytes = fs::read(path).unwrap();
    let page = 4096;
    assert!(bytes.len() >= 6 * page, "store too small: {}", bytes.len());
    for byte in &mut bytes[3 * page..4 * page] {
        *byte = 0x5a;
    }
    fs::write(path, bytes).unwrap();
}

fn filled_store(path: &Path) {
    let store = open(path, WITH_ITEMS);
    let rt = runtime();
    for batch in 0..10 {
        insert_items(&store, &rt, batch * 100, 100);
    }
    // Move the rows into the main file: the connection that closes last (a reader cannot) is the
    // one that would checkpoint, and `damage` needs the pages in the file.
    rt.block_on(
        store
            .database
            .write(|s| query(s, "PRAGMA wal_checkpoint(TRUNCATE)", &[]).map(drop)),
    )
    .unwrap();
    store.close();
}

#[test]
fn the_integrity_check_passes_on_a_healthy_store_and_fails_on_a_damaged_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("metadata.sqlite");
    filled_store(&path);
    let store = open(&path, WITH_ITEMS);
    let rt = runtime();
    let report = rt.block_on(store.database.check_integrity()).unwrap();
    assert!(report.ok, "{report:?}");
    assert_eq!(store.database.info().integrity, Some(report));
    store.close();
    damage(&path);
    // Checked on demand (opened without the check): the failure is reported, nothing replaced.
    let store = open(&path, WITH_ITEMS);
    let report = rt.block_on(store.database.check_integrity()).unwrap();
    assert!(!report.ok);
    assert_ne!(report.findings.len(), 0);
    assert!(matches!(store.database.state(), StandardState::Warning(_)));
    store.close();
    // Checked at open (asked for, as after an unexpected shutdown): kept and replaced.
    let store = open_backend(
        Arc::new(SqliteBackend::new(&path)),
        WITH_ITEMS,
        DatabaseOptions {
            check_integrity: true,
            ..options()
        },
    );
    let events = store.drain();
    assert!(
        events.contains(&DatabaseEvent::IntegrityChecked {
            ok: false,
            findings: events
                .iter()
                .find_map(|e| match e {
                    DatabaseEvent::IntegrityChecked { findings, .. } => Some(*findings),
                    _ => None,
                })
                .unwrap(),
            at_open: true
        })
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, DatabaseEvent::DamagedPreserved { .. }))
    );
    assert!(matches!(store.database.state(), StandardState::Warning(_)));
    assert_eq!(item_count(&store, &rt), 0);
    store.close();
}

#[test]
fn a_store_left_open_is_checked_at_the_next_open() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("metadata.sqlite");
    let store = open(&path, WITH_ITEMS);
    // An unexpected end: the threads never close the store, so `in_use` stays set.
    let rt = runtime();
    rt.block_on(
        store
            .database
            .write(|s| s.execute("UPDATE store_info SET in_use = 1", &[]).map(drop)),
    )
    .unwrap();
    std::mem::forget(store);
    let next = open(&path, WITH_ITEMS);
    assert!(next.drain().contains(&DatabaseEvent::IntegrityChecked {
        ok: true,
        findings: 0,
        at_open: true
    }));
    next.close();
}

#[test]
fn readers_run_in_parallel_with_continuous_writes() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir.path().join("metadata.sqlite"), WITH_ITEMS);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .build()
        .unwrap();
    let database = store.database.clone();
    let writes = rt.spawn(async move {
        for batch in 0..50_i64 {
            let rows: Vec<Vec<DbValue>> = (0..20)
                .map(|i| {
                    let id = batch * 20 + i;
                    vec![
                        DbValue::Integer(id),
                        DbValue::Text(format!("n{id}")),
                        DbValue::Integer(id),
                    ]
                })
                .collect();
            database
                .write(move |s| {
                    transaction(s, |s| {
                        insert_many(s, "test_items", &["id", "name", "at"], &rows)
                    })
                })
                .await
                .unwrap();
        }
    });
    let mut readers = Vec::new();
    for _ in 0..4 {
        let database = store.database.clone();
        readers.push(rt.spawn(async move {
            let mut seen = 0;
            let mut last = 0;
            for _ in 0..50 {
                let count = loop {
                    match database
                        .read(|s| query(s, "SELECT count(*) FROM test_items", &[]))
                        .await
                    {
                        Ok(rows) => break rows.rows[0][0].as_i64().unwrap_or(-1),
                        Err(DbError::Busy) => tokio::task::yield_now().await,
                        Err(other) => panic!("{other:?}"),
                    }
                };
                // Whole batches only (a transaction is never seen half-done), never fewer.
                assert_eq!(count % 20, 0);
                assert!(count >= last);
                last = count;
                seen += 1;
            }
            seen
        }));
    }
    rt.block_on(async {
        writes.await.unwrap();
        for reader in readers {
            assert_eq!(reader.await.unwrap(), 50);
        }
    });
    assert_eq!(
        rt.block_on(
            store
                .database
                .read(|s| query(s, "SELECT count(*) FROM test_items", &[]))
        )
        .unwrap()
        .rows[0][0],
        DbValue::Integer(1000)
    );
    store.close();
}

#[test]
fn a_full_queue_answers_busy_at_once_and_requests_never_run_on_the_caller() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_backend(
        Arc::new(SqliteBackend::new(dir.path().join("metadata.sqlite"))),
        MIGRATIONS,
        DatabaseOptions {
            queue_capacity: 2,
            read_connections: 1,
            ..options()
        },
    );
    let rt = runtime();
    // The request runs on a database thread, never on the runtime's.
    let name = rt
        .block_on(
            store
                .database
                .write(|_| Ok(std::thread::current().name().unwrap_or_default().to_owned())),
        )
        .unwrap();
    assert_eq!(name, "swr-db-write");
    let name = rt
        .block_on(
            store
                .database
                .read(|_| Ok(std::thread::current().name().unwrap_or_default().to_owned())),
        )
        .unwrap();
    assert_eq!(name, "swr-db-read-0");
    // Hold the writer, then fill its queue: the next request is refused without waiting.
    let release = Arc::new(AtomicBool::new(false));
    let held = Arc::clone(&release);
    let blocker = store.database.clone();
    let pending = std::thread::spawn(move || {
        runtime().block_on(blocker.write(move |_| {
            while !held.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(1));
            }
            Ok(())
        }))
    });
    std::thread::sleep(Duration::from_millis(100));
    let queued: Vec<_> = (0..2)
        .map(|_| {
            let database = store.database.clone();
            std::thread::spawn(move || runtime().block_on(database.write(|_| Ok(()))))
        })
        .collect();
    std::thread::sleep(Duration::from_millis(100));
    let started = Instant::now();
    assert_eq!(
        rt.block_on(store.database.write(|_| Ok(()))),
        Err(DbError::Busy)
    );
    assert!(started.elapsed() < Duration::from_millis(50));
    release.store(true, Ordering::Release);
    pending.join().unwrap().unwrap();
    for request in queued {
        request.join().unwrap().unwrap();
    }
    store.close();
    assert_eq!(
        rt.block_on(store.database.write(|_| Ok(()))),
        Err(DbError::Unavailable)
    );
}

#[test]
fn a_snapshot_taken_during_writes_is_consistent_and_an_export_restores_every_table() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir.path().join("metadata.sqlite"), WITH_ITEMS);
    let rt = runtime();
    insert_items(&store, &rt, 0, 500);
    let writer = store.database.clone();
    let writing = std::thread::spawn(move || {
        let rt = runtime();
        for batch in 1..=20_i64 {
            rt.block_on(writer.write(move |s| {
                let rows: Vec<Vec<DbValue>> = (0..50)
                    .map(|i| {
                        let id = 10_000 + batch * 50 + i;
                        vec![
                            DbValue::Integer(id),
                            DbValue::Text(format!("w{id}")),
                            DbValue::Integer(id),
                        ]
                    })
                    .collect();
                transaction(s, |s| {
                    insert_many(s, "test_items", &["id", "name", "at"], &rows)
                })
            }))
            .unwrap();
        }
    });
    let copy = dir.path().join("copy.sqlite");
    let export = dir.path().join("export.jsonl");
    let file = rt
        .block_on(store.database.snapshot(SnapshotForm::File, copy.clone()))
        .unwrap();
    assert_eq!(file.schema_version, 26);
    let logical = rt
        .block_on(
            store
                .database
                .snapshot(SnapshotForm::Logical, export.clone()),
        )
        .unwrap();
    writing.join().unwrap();
    assert_eq!(logical.tables, 26);
    assert_eq!(
        logical.rows % 50,
        1,
        "the store information row and whole batches"
    );
    // The file copy opens, passes the integrity check and holds whole batches.
    let copied = open(&copy, WITH_ITEMS);
    assert!(rt.block_on(copied.database.check_integrity()).unwrap().ok);
    assert_eq!(item_count(&copied, &rt) % 50, 0);
    copied.close();
    // The export restores into an empty store with every row and value equal.
    let target = open(&dir.path().join("restored.sqlite"), WITH_ITEMS);
    let imported = rt.block_on(target.database.import(export.clone())).unwrap();
    assert_eq!(imported, logical);
    let dump = |database: &Database| {
        rt.block_on(database.read(|s| {
            let items = query(s, "SELECT id, name, at FROM test_items ORDER BY id", &[])?;
            let info = query(s, "SELECT * FROM store_info", &[])?;
            Ok((items, info))
        }))
        .unwrap()
    };
    let (restored_items, restored_info) = dump(&target.database);
    // The export and the restored store agree row for row.
    let reexport = dir.path().join("reexport.jsonl");
    rt.block_on(
        target
            .database
            .snapshot(SnapshotForm::Logical, reexport.clone()),
    )
    .unwrap();
    let strip = |text: String| text.lines().skip(1).map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(
        strip(fs::read_to_string(&export).unwrap()),
        strip(fs::read_to_string(&reexport).unwrap())
    );
    assert_eq!(restored_info.rows.len(), 1);
    assert_eq!(i64::try_from(restored_items.rows.len()).unwrap() % 50, 0);
    // A second import is refused: the store is no longer empty.
    assert_eq!(
        rt.block_on(target.database.import(export.clone())),
        Err(DbError::NotEmpty)
    );
    // An export of another schema version is refused.
    let older = open(&dir.path().join("older.sqlite"), MIGRATIONS);
    assert_eq!(
        rt.block_on(older.database.import(export)),
        Err(DbError::ExportInvalid("schema version"))
    );
    older.close();
    target.close();
    store.close();
}

#[test]
fn a_server_backend_of_the_configuration_is_not_implemented_and_nothing_is_created() {
    let dir = tempfile::tempdir().unwrap();
    let settings = swr_config::Database {
        backend: swr_config::DatabaseBackend::Postgresql,
        host: "db.example.org".into(),
        user: "swr".into(),
        ..swr_config::Database::default()
    };
    let threads = ThreadManager::new();
    let database =
        Database::open_config(&settings, dir.path(), options(), &threads, EventBus::new());
    let StandardState::Error(reason) = database.state() else {
        panic!("expected Error");
    };
    assert_eq!(reason.code(), "storage.database_not_implemented");
    assert_eq!(database.backend(), BackendKind::Postgresql);
    assert_eq!(
        fs::read_dir(dir.path()).unwrap().count(),
        0,
        "no SQLite fallback"
    );
    assert!(database.shutdown(Duration::from_secs(1)));
}

#[test]
fn the_default_configuration_opens_sqlite_in_the_data_directory() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = Database::open_config(
        &swr_config::Database::default(),
        dir.path(),
        options(),
        &threads,
        EventBus::new(),
    );
    assert_eq!(database.state(), StandardState::Running);
    assert!(dir.path().join("metadata.sqlite").is_file());
    assert!(database.shutdown(Duration::from_secs(5)));
}

// ---- server behaviors, with a fake backend ------------------------------------------------

const BASELINE_SQL: &str = include_str!("migrations/sqlite/0001_baseline.sql");
const ITEMS_SQL: &str = "CREATE TABLE test_items (id INTEGER NOT NULL PRIMARY KEY,                          name TEXT NOT NULL, at INTEGER NOT NULL);";

/// The fake server runs SQLite underneath and registers the same scripts as its own.
const SERVER_SET: &[Migration] = &[
    Migration {
        number: 1,
        name: "baseline",
        scripts: &[(BackendKind::Postgresql, BASELINE_SQL)],
    },
    Migration {
        number: 2,
        name: "test_items",
        scripts: &[(BackendKind::Postgresql, ITEMS_SQL)],
    },
];

/// A server that can be taken down and brought back. Its connection error carries the password
/// it was given, as a careless driver could: the store must never let it out.
struct FakeServer {
    up: Arc<AtomicBool>,
    attempts: Arc<AtomicU32>,
    password: String,
    inner: SqliteBackend,
}

struct FakeSession {
    up: Arc<AtomicBool>,
    inner: Box<dyn Session>,
}

impl FakeSession {
    fn check(&self) -> Result<(), DbError> {
        if self.up.load(Ordering::Acquire) {
            Ok(())
        } else {
            Err(DbError::Unavailable)
        }
    }
}

impl Session for FakeSession {
    fn kind(&self) -> BackendKind {
        BackendKind::Postgresql
    }
    fn execute(&mut self, sql: &str, params: &[DbValue]) -> Result<u64, DbError> {
        self.check()?;
        self.inner.execute(sql, params)
    }
    fn query_each(
        &mut self,
        sql: &str,
        params: &[DbValue],
        row: &mut dyn FnMut(&[DbValue]) -> Result<(), DbError>,
    ) -> Result<Vec<String>, DbError> {
        self.check()?;
        self.inner.query_each(sql, params, row)
    }
    fn execute_script(&mut self, sql: &str) -> Result<(), DbError> {
        self.check()?;
        self.inner.execute_script(sql)
    }
    fn begin(&mut self) -> Result<(), DbError> {
        self.check()?;
        self.inner.begin()
    }
    fn commit(&mut self) -> Result<(), DbError> {
        self.inner.commit()
    }
    fn rollback(&mut self) -> Result<(), DbError> {
        self.inner.rollback()
    }
    fn defer_constraints(&mut self) -> Result<(), DbError> {
        self.inner.defer_constraints()
    }
    fn tables(&mut self) -> Result<Vec<String>, DbError> {
        self.check()?;
        self.inner.tables()
    }
    fn upsert_statement(&self, table: &str, columns: &[&str], keys: &[&str]) -> String {
        self.inner.upsert_statement(table, columns, keys)
    }
}

impl Backend for FakeServer {
    fn kind(&self) -> BackendKind {
        BackendKind::Postgresql
    }
    fn prepare(&self) -> Result<bool, DbError> {
        Ok(false)
    }
    fn connect(&self, purpose: Purpose) -> Result<Box<dyn Session>, DbError> {
        self.attempts.fetch_add(1, Ordering::AcqRel);
        if !self.up.load(Ordering::Acquire) {
            // The driver's message would name the password; only the typed error leaves.
            let _driver_message = format!("connection refused for password {}", self.password);
            return Err(DbError::Unavailable);
        }
        self.inner.prepare()?;
        Ok(Box::new(FakeSession {
            up: Arc::clone(&self.up),
            inner: self.inner.connect(purpose)?,
        }))
    }
    fn integrity(&self, session: &mut dyn Session) -> Result<Vec<String>, DbError> {
        session.tables().map(|_| Vec::new())
    }
    fn engine_version(&self, _: &mut dyn Session) -> Result<String, DbError> {
        Ok("Fake 1".into())
    }
    fn size(&self) -> Option<u64> {
        None
    }
}

#[test]
#[allow(clippy::too_many_lines)] // one scenario: down, up, lost, back
fn an_unreachable_server_is_retried_with_back_off_never_replaced_and_never_blocks_acquisition() {
    let dir = tempfile::tempdir().unwrap();
    let up = Arc::new(AtomicBool::new(false));
    let attempts = Arc::new(AtomicU32::new(0));
    let server = Arc::new(FakeServer {
        up: Arc::clone(&up),
        attempts: Arc::clone(&attempts),
        password: "s3cret-password".into(),
        inner: SqliteBackend::new(dir.path().join("server-side.sqlite")),
    });
    let store = open_backend(
        server,
        SERVER_SET,
        DatabaseOptions {
            reconnect_initial: Duration::from_millis(20),
            reconnect_max: Duration::from_millis(80),
            ..options()
        },
    );
    let StandardState::Error(reason) = store.database.state() else {
        panic!("expected Error");
    };
    assert_eq!(reason.code(), "storage.database_unavailable");
    assert_eq!(
        store.database.info().connection,
        ConnectionState::Connecting
    );

    // A reception loop keeps its cadence while every database request is refused at once.
    let acquisition = std::thread::spawn({
        let database = store.database.clone();
        move || {
            let rt = runtime();
            let mut times = Vec::new();
            for _ in 0..50 {
                let started = Instant::now();
                let answer = rt.block_on(database.write(|_| Ok(())));
                assert_eq!(answer, Err(DbError::Unavailable));
                times.push(started.elapsed());
                std::thread::sleep(Duration::from_millis(2));
            }
            times
        }
    });
    let mut times = acquisition.join().unwrap();
    times.sort();
    // A request that waited for the connection would take as long as the back-off (up to 80 ms)
    // every time: the typical request answers at once. A loaded machine may delay a single one
    // (a preempted thread), never most of them.
    let (typical, slowest) = (times[times.len() / 2], times[times.len() - 1]);
    assert!(typical < Duration::from_millis(20), "{typical:?}");
    assert!(slowest < Duration::from_secs(1), "{slowest:?}");
    // The connection is retried: wait for the attempts instead of assuming the time they take on
    // a loaded machine.
    let deadline = Instant::now() + Duration::from_secs(10);
    while attempts.load(Ordering::Acquire) < 2 {
        assert!(
            Instant::now() < deadline,
            "the connection is not retried ({})",
            attempts.load(Ordering::Acquire)
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let waits: Vec<Duration> = store
        .drain()
        .into_iter()
        .filter_map(|e| match e {
            DatabaseEvent::Unreachable { retry_in, .. } => Some(retry_in),
            _ => None,
        })
        .collect();
    assert!(waits.iter().all(|w| *w <= Duration::from_millis(80)));
    assert!(waits.windows(2).all(|w| w[0] <= w[1]));
    // No fallback: nothing but the fake server's own file appears.
    let files: Vec<String> = fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(files.is_empty(), "{files:?}");

    // The server comes up: the store connects, migrates and serves.
    up.store(true, Ordering::Release);
    let deadline = Instant::now() + Duration::from_secs(5);
    while store.database.info().connection != ConnectionState::Connected {
        assert!(
            Instant::now() < deadline,
            "never connected: {:?} {:?}",
            store.database.info(),
            store.drain()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(store.database.state(), StandardState::Running);
    assert_eq!(store.database.info().schema_version, Some(2));
    assert!(store.database.info().latency.is_some());
    let rt = runtime();
    insert_items(&store, &rt, 1, 2);

    // The connection is lost: `Warning` while reconnecting, then served again.
    up.store(false, Ordering::Release);
    assert_eq!(
        rt.block_on(
            store
                .database
                .write(|s| s.execute("DELETE FROM test_items", &[]))
        ),
        Err(DbError::Unavailable)
    );
    // The refusal is answered before the writer has noted the loss: wait for the state.
    let deadline = Instant::now() + Duration::from_secs(5);
    while store.database.info().connection != ConnectionState::Reconnecting {
        assert!(Instant::now() < deadline, "the loss was not noted");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(matches!(store.database.state(), StandardState::Warning(_)));
    assert_eq!(
        store.database.info().connection,
        ConnectionState::Reconnecting
    );
    up.store(true, Ordering::Release);
    let deadline = Instant::now() + Duration::from_secs(5);
    while store.database.info().connection != ConnectionState::Connected {
        assert!(Instant::now() < deadline, "never reconnected");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(item_count(&store, &rt), 2);

    // No event, state or error carries the password.
    let seen = Mutex::new(String::new());
    for event in store.drain() {
        let _ = write!(seen.lock().unwrap(), "{event:?}");
    }
    let _ = write!(
        seen.lock().unwrap(),
        "{:?} {:?}",
        store.database.info(),
        store.database.state()
    );
    assert!(!seen.lock().unwrap().contains("s3cret"));
    store.close();
    drop(store.threads);
}

/// Writes the fixture of the current schema version (`tests/data/db/sqlite/vNNNN.sqlite`). Run
/// once when a migration is released: `cargo test -p swr-storage -- --ignored write_the_fixture`.
#[test]
#[ignore = "writes a committed fixture; run when a migration is released"]
fn write_the_fixture_of_the_current_version() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/db/sqlite");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("v{:04}.sqlite", super::migrations::latest()));
    assert!(!path.exists(), "a released fixture is never rewritten");
    let store = open(&path, MIGRATIONS);
    assert_eq!(store.database.state(), StandardState::Running);
    store.close();
}
