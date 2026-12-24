// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the backups (task 030): round trip, verification, the malicious archives, migration
//! of an older backup, rollback of a failed apply, content of an archive, schedule and kept count.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use swr_config::ConfigManager;
use swr_core::{EventBus, Subscription, ThreadManager};

use super::archive::{
    ARCHIVE_VERSION, CONFIGURATION_ENTRY, DATABASE_ENTRY, Entry, Limits, MAGIC, MANIFEST_ENTRY,
};
use super::manifest::Manifest;
use super::*;
use crate::db::backends::SqliteBackend;
use crate::db::contract::{Backend, Purpose, query};
use crate::db::migrations::MIGRATIONS;
use crate::db::{DatabaseOptions, DbValue, export, migrations};
use crate::files::hex;

struct Fixture {
    _dir: tempfile::TempDir,
    data: PathBuf,
    _threads: ThreadManager,
    database: Database,
    config: Arc<ConfigManager>,
    backups: Backups,
    events: Subscription<BackupEvent>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.database.shutdown(Duration::from_secs(5));
    }
}

fn fixture_with(limits: Limits) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    fs::create_dir_all(&data).unwrap();
    let threads = ThreadManager::new();
    let database = Database::open(
        Arc::new(SqliteBackend::new(data.join("metadata.sqlite"))),
        DatabaseOptions {
            app_version: "test-1".into(),
            ..DatabaseOptions::default()
        },
        &threads,
        EventBus::new(),
    );
    let mut settings = swr_config::Settings::default();
    settings.general.data_dir = data.clone();
    let config = Arc::new(ConfigManager::new(settings, EventBus::new()));
    let bus = EventBus::new();
    let events = bus.subscribe(64);
    let backups = Backups::new(
        database.clone(),
        Arc::clone(&config),
        BackupOptions {
            data_dir: data.clone(),
            app_version: "test-1".into(),
            limits,
            busy: Arc::new(|| false),
            events: bus,
        },
    );
    Fixture {
        _dir: dir,
        data,
        _threads: threads,
        database,
        config,
        backups,
        events,
    }
}

fn fixture() -> Fixture {
    fixture_with(Limits::default())
}

const INSERT_RUN: &str = "INSERT INTO retention_runs (id, policy_id, policy_name, action, criterion, \
     run_trigger, started_at, ended_at, outcome, outcome_detail, files_removed, bytes_released, \
     errors) VALUES (?, 'p', 'Policy', 'delete', 'maxAgeDays=30', 'manual', 1, 2, 'completed', \
     NULL, 0, 0, 0)";

fn insert_runs(database: &Database, ids: &[&str]) {
    let ids: Vec<String> = ids.iter().map(|s| (*s).to_owned()).collect();
    database
        .write_blocking(move |session| {
            for id in &ids {
                session.execute(INSERT_RUN, &[DbValue::text(id)])?;
            }
            Ok(())
        })
        .unwrap();
}

fn runs(database: &Database) -> Vec<String> {
    database
        .read_blocking(|session| {
            let rows = query(session, "SELECT id FROM retention_runs ORDER BY id", &[])?;
            Ok(rows
                .rows
                .into_iter()
                .filter_map(|row| match row.into_iter().next() {
                    Some(DbValue::Text(id)) => Some(id),
                    _ => None,
                })
                .collect())
        })
        .unwrap()
}

impl Fixture {
    fn set(&self, section: &str, option: &str, value: Value) {
        let snapshot = self.config.snapshot();
        let mut document = snapshot.settings().to_value().unwrap();
        document[section][option] = value;
        self.config
            .apply_document(snapshot.revision(), &document)
            .unwrap();
    }

    fn document(&self) -> Value {
        self.config.snapshot().settings().to_value().unwrap()
    }

    fn create(&self) -> BackupInfo {
        self.backups.request_create().unwrap();
        assert!(self.backups.run_queued_blocking());
        let last = self.backups.status().last.unwrap();
        assert_eq!(last.error, None);
        last.created.unwrap()
    }

    /// Uploads `bytes` and verifies or restores them; the report of the job.
    fn upload(&self, bytes: &[u8], restore: bool) -> JobReport {
        let slot = self.backups.begin_upload().unwrap();
        fs::write(slot.path(), bytes).unwrap();
        slot.submit(restore, true).unwrap();
        assert!(self.backups.run_queued_blocking());
        self.backups.status().last.unwrap()
    }

    fn staging_is_empty(&self) -> bool {
        let tmp = self.data.join("tmp");
        [STAGING_DIR, UPLOAD_DIR].iter().all(|name| {
            fs::read_dir(tmp.join(name)).map_or(true, |mut entries| entries.next().is_none())
        })
    }
}

fn code(report: &JobReport) -> Option<&'static str> {
    report.error.as_ref().map(|(code, _)| *code)
}

fn detail(report: &JobReport) -> String {
    report
        .error
        .as_ref()
        .map(|(_, d)| d.clone())
        .unwrap_or_default()
}

// --- Crafted archives -------------------------------------------------------------------------

/// An entry of a crafted archive.
struct Part {
    name: String,
    method: u8,
    content: Vec<u8>,
    /// Declared length when it is not the length of the content.
    size: Option<u64>,
    /// Declared digest when it is not the digest of the content.
    digest: Option<[u8; 32]>,
}

fn part(name: &str, method: u8, content: &[u8]) -> Part {
    Part {
        name: name.to_owned(),
        method,
        content: content.to_vec(),
        size: None,
        digest: None,
    }
}

fn craft(version: u16, parts: &[Part]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&version.to_le_bytes());
    for p in parts {
        let stored = if p.method == 1 {
            miniz_oxide::deflate::compress_to_vec(&p.content, 6)
        } else {
            p.content.clone()
        };
        out.push(1);
        out.extend_from_slice(&u16::try_from(p.name.len()).unwrap().to_le_bytes());
        out.extend_from_slice(p.name.as_bytes());
        out.push(p.method);
        out.extend_from_slice(&(stored.len() as u64).to_le_bytes());
        out.extend_from_slice(&p.size.unwrap_or(p.content.len() as u64).to_le_bytes());
        let digest: [u8; 32] = p
            .digest
            .unwrap_or_else(|| Sha256::digest(&p.content).into());
        out.extend_from_slice(&digest);
        out.extend_from_slice(&stored);
    }
    out.push(0);
    out.extend_from_slice(&u16::try_from(parts.len()).unwrap().to_le_bytes());
    let digest = Sha256::digest(&out);
    out.extend_from_slice(&digest);
    out
}

fn manifest_for(
    configuration: &[u8],
    database: &[u8],
    config_version: u64,
    db_version: u32,
) -> Vec<u8> {
    Manifest {
        kind: BackupKind::Manual,
        application: "test-0".into(),
        created_at: "2026-11-25T00:00:00Z".into(),
        configuration_schema_version: config_version,
        database_schema_version: db_version,
        database_engine: "sqlite".into(),
        entries: vec![
            Entry {
                name: CONFIGURATION_ENTRY,
                size: configuration.len() as u64,
                sha256: hex(&Sha256::digest(configuration)),
            },
            Entry {
                name: DATABASE_ENTRY,
                size: database.len() as u64,
                sha256: hex(&Sha256::digest(database)),
            },
        ],
    }
    .to_bytes()
}

/// A valid archive of the three contents.
fn archive_of(
    configuration: &[u8],
    database: &[u8],
    config_version: u64,
    db_version: u32,
) -> Vec<u8> {
    let manifest = manifest_for(configuration, database, config_version, db_version);
    craft(
        ARCHIVE_VERSION,
        &[
            part(MANIFEST_ENTRY, 0, &manifest),
            part(CONFIGURATION_ENTRY, 1, configuration),
            part(DATABASE_ENTRY, 1, database),
        ],
    )
}

/// The configuration and database contents of a backup made by `fixture`.
fn contents_of(fixture: &Fixture, info: &BackupInfo) -> (Vec<u8>, Vec<u8>) {
    let staging = fixture.data.join("inspect");
    fs::create_dir_all(&staging).unwrap();
    let extracted = archive::read(
        &fixture.backups.path_of(&info.id).unwrap(),
        &Limits::default(),
        &staging,
    )
    .unwrap();
    let configuration = fs::read(&extracted.configuration).unwrap();
    let database = fs::read(&extracted.database).unwrap();
    fs::remove_dir_all(&staging).unwrap();
    (configuration, database)
}

/// A logical export at schema version `version` holding the retention runs `ids`.
fn old_export(dir: &Path, version: u32, ids: &[&str]) -> Vec<u8> {
    let set: Vec<_> = MIGRATIONS.iter().take(version as usize).copied().collect();
    let backend = SqliteBackend::new(dir.join(format!("old-{version}.sqlite")));
    backend.prepare().unwrap();
    let mut session = backend.connect(Purpose::Write).unwrap();
    migrations::apply(session.as_mut(), &set, 0, "test-0").unwrap();
    for id in ids {
        session.execute(INSERT_RUN, &[DbValue::text(*id)]).unwrap();
    }
    let mut out = Vec::new();
    export::export(session.as_mut(), &set, &mut out, "test-0").unwrap();
    out
}

// --- Round trip ------------------------------------------------------------------------------

#[test]
fn a_backup_restored_into_an_empty_data_directory_reproduces_the_configuration_and_the_database() {
    let source = fixture();
    source.set("storage", "minFreeMib", json!(1024));
    source.set("network", "port", json!(8091));
    insert_runs(&source.database, &["run-a", "run-b"]);
    let info = source.create();
    assert_eq!(info.kind, BackupKind::Manual);
    assert_eq!(source.backups.list().unwrap(), vec![info.clone()]);
    let bytes = fs::read(source.backups.path_of(&info.id).unwrap()).unwrap();

    let target = fixture();
    let report = target.upload(&bytes, true);
    assert_eq!(report.error, None, "{report:?}");
    let restored = report.restored.unwrap();
    assert_eq!(target.document()["storage"]["minFreeMib"], json!(1024));
    assert_eq!(runs(&target.database), vec!["run-a", "run-b"]);
    // Machine-local options stay the station's.
    assert_eq!(
        target.document()["general"]["dataDir"],
        json!(target.data.to_string_lossy())
    );
    assert!(
        restored
            .restart_required
            .iter()
            .any(|k| k == "network.port")
    );
    assert!(parse_id(&restored.safety_backup).is_some_and(|(_, k)| k == BackupKind::Safety));
    assert!(target.staging_is_empty());
    assert!(target.database.integrity_blocking().unwrap().ok);
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_in_the_backup_directory_is_not_a_backup() {
    let station = fixture();
    let info = station.create();
    let outside = tempfile::tempdir().unwrap();
    let secret = outside.path().join("secret.bin");
    fs::write(&secret, b"secret").unwrap();
    let id = "backup-20200101T000000Z-manual";
    std::os::unix::fs::symlink(
        &secret,
        station
            .backups
            .directory()
            .join(format!("{id}.{}", super::EXTENSION)),
    )
    .unwrap();
    assert!(station.backups.path_of(&info.id).is_ok());
    assert!(matches!(
        station.backups.path_of(id),
        Err(super::BackupError::NotFound)
    ));
}

#[test]
fn a_stored_backup_verifies_and_restores_on_the_same_station() {
    let station = fixture();
    insert_runs(&station.database, &["kept"]);
    let info = station.create();
    insert_runs(&station.database, &["after"]);
    station.set("storage", "minFreeMib", json!(2048));

    station.backups.request_verify(&info.id).unwrap();
    assert!(station.backups.run_queued_blocking());
    let verified = station.backups.status().last.unwrap();
    assert_eq!(verified.error, None);
    let report = verified.verified.unwrap();
    assert_eq!(report.kind, BackupKind::Manual);
    assert!(!report.database_migrated && !report.configuration_migrated);
    assert_eq!(
        runs(&station.database),
        vec!["after", "kept"],
        "nothing applied"
    );

    assert_eq!(
        station.backups.request_restore(&info.id, false),
        Err(BackupError::ConfirmationRequired)
    );
    station.backups.request_restore(&info.id, true).unwrap();
    assert!(station.backups.run_queued_blocking());
    assert_eq!(station.backups.status().last.unwrap().error, None);
    assert_eq!(runs(&station.database), vec!["kept"]);
    assert_eq!(station.document()["storage"]["minFreeMib"], json!(512));
    let events: Vec<BackupEvent> =
        std::iter::from_fn(|| station.events.try_recv().map(|d| d.event)).collect();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, BackupEvent::RestoreStarting { .. }))
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, BackupEvent::Restored { .. }))
    );
}

// --- Verification ----------------------------------------------------------------------------

#[test]
fn verification_detects_a_flipped_byte_a_missing_entry_and_a_wrong_checksum() {
    let station = fixture();
    insert_runs(&station.database, &["one"]);
    let info = station.create();
    let bytes = fs::read(station.backups.path_of(&info.id).unwrap()).unwrap();
    assert_eq!(code(&station.upload(&bytes, false)), None);

    // A flipped byte anywhere: in the compressed data, in a header, in the trailer.
    for at in [bytes.len() / 2, 12, bytes.len() - 1] {
        let mut flipped = bytes.clone();
        flipped[at] ^= 0x01;
        let report = station.upload(&flipped, false);
        assert!(
            matches!(
                code(&report),
                Some("storage.backup_invalid" | "storage.backup_newer")
            ),
            "byte {at}: {report:?}"
        );
    }

    let (configuration, database) = contents_of(&station, &info);
    let manifest = manifest_for(&configuration, &database, 2, 25);
    let missing = craft(
        ARCHIVE_VERSION,
        &[
            part(MANIFEST_ENTRY, 0, &manifest),
            part(CONFIGURATION_ENTRY, 1, &configuration),
        ],
    );
    let report = station.upload(&missing, false);
    assert_eq!(code(&report), Some("storage.backup_invalid"));
    assert_eq!(detail(&report), "missing_entry");

    // The container is consistent, but the manifest names another checksum.
    let mut other = database.clone();
    other.extend_from_slice(b"\n");
    let wrong_manifest = manifest_for(&configuration, &other, 2, 25);
    let wrong = craft(
        ARCHIVE_VERSION,
        &[
            part(MANIFEST_ENTRY, 0, &wrong_manifest),
            part(CONFIGURATION_ENTRY, 1, &configuration),
            part(DATABASE_ENTRY, 1, &database),
        ],
    );
    let report = station.upload(&wrong, false);
    assert_eq!(detail(&report), "checksum");

    // An entry whose declared digest is not its content's.
    let mut tampered = part(DATABASE_ENTRY, 1, &database);
    tampered.digest = Some([7; 32]);
    let report = station.upload(
        &craft(
            ARCHIVE_VERSION,
            &[
                part(MANIFEST_ENTRY, 0, &manifest),
                part(CONFIGURATION_ENTRY, 1, &configuration),
                tampered,
            ],
        ),
        false,
    );
    assert_eq!(detail(&report), "checksum");
    assert!(station.staging_is_empty());
}

// --- Malicious archives ----------------------------------------------------------------------

#[test]
#[allow(clippy::too_many_lines)] // one case per kind of malicious archive
fn malicious_archives_are_rejected_and_nothing_is_applied() {
    let station = fixture_with(Limits {
        max_archive_bytes: 256 << 10,
        max_total_bytes: 1 << 20,
        ..Limits::default()
    });
    insert_runs(&station.database, &["current"]);
    let info = station.create();
    let (configuration, database) = contents_of(&station, &info);
    let good = archive_of(&configuration, &database, 2, 25);
    assert_eq!(code(&station.upload(&good, false)), None);
    let manifest = manifest_for(&configuration, &database, 2, 25);
    let entries = |extra: Vec<Part>| {
        let mut parts = vec![
            part(MANIFEST_ENTRY, 0, &manifest),
            part(CONFIGURATION_ENTRY, 1, &configuration),
            part(DATABASE_ENTRY, 1, &database),
        ];
        parts.extend(extra);
        parts
    };

    let mut cases: Vec<(&str, Vec<u8>, &str)> = Vec::new();
    // Entry names outside the allow-list.
    for name in [
        "../manifest.json",
        "manifest.json/../../x",
        "/etc/passwd",
        "C:\\x",
        "database.jsonl",
    ] {
        let mut parts = entries(Vec::new());
        parts[0].name = name.to_owned();
        cases.push((
            "traversal",
            craft(ARCHIVE_VERSION, &parts),
            "entry_not_allowed",
        ));
    }
    cases.push((
        "extra entry",
        craft(ARCHIVE_VERSION, &entries(vec![part("extra.bin", 0, b"x")])),
        "entry_not_allowed",
    ));
    cases.push((
        "oversized upload",
        {
            let mut big = good.clone();
            big.resize((256 << 10) + 1, 0);
            big
        },
        "too_large",
    ));
    // A compression bomb: a small entry that inflates past its declared length, and one that
    // declares more than the total allowed.
    let zeros = vec![0_u8; 4 << 20];
    let mut bomb = part(DATABASE_ENTRY, 1, &zeros);
    bomb.size = Some(1000);
    cases.push((
        "bomb past the declared length",
        craft(
            ARCHIVE_VERSION,
            &[
                part(MANIFEST_ENTRY, 0, &manifest),
                part(CONFIGURATION_ENTRY, 1, &configuration),
                bomb,
            ],
        ),
        "too_large",
    ));
    cases.push((
        "bomb past the total",
        craft(
            ARCHIVE_VERSION,
            &[
                part(MANIFEST_ENTRY, 0, &manifest),
                part(CONFIGURATION_ENTRY, 1, &configuration),
                part(DATABASE_ENTRY, 1, &zeros),
            ],
        ),
        "too_large",
    ));
    cases.push(("truncated", good[..good.len() - 40].to_vec(), "truncated"));
    cases.push(("truncated header", good[..9].to_vec(), "truncated"));
    cases.push((
        "wrong type",
        b"PK\x03\x04 a zip file".to_vec(),
        "wrong_type",
    ));
    cases.push(("empty", Vec::new(), "wrong_type"));
    cases.push((
        "newer archive",
        craft(ARCHIVE_VERSION + 1, &entries(Vec::new())),
        "archive format 2",
    ));
    let newer_manifest = {
        let mut value: Value = serde_json::from_slice(&manifest).unwrap();
        value["formatVersion"] = json!(2);
        serde_json::to_vec(&value).unwrap()
    };
    let mut parts = entries(Vec::new());
    parts[0] = part(MANIFEST_ENTRY, 0, &newer_manifest);
    cases.push((
        "newer manifest",
        craft(ARCHIVE_VERSION, &parts),
        "manifest format 2",
    ));
    cases.push((
        "newer configuration",
        archive_of(&configuration, &database, 99, 20),
        "configuration schema 99",
    ));
    cases.push((
        "newer database",
        archive_of(&configuration, &database, 2, 999),
        "database schema 999",
    ));
    let invalid_configuration = {
        let mut value: Value = serde_json::from_slice(&configuration).unwrap();
        value["storage"]["minFreeMib"] = json!("lots");
        serde_json::to_vec(&value).unwrap()
    };
    cases.push((
        "invalid configuration",
        archive_of(&invalid_configuration, &database, 2, 25),
        "storage.minFreeMib",
    ));
    // A removal that references a run the export does not hold: the foreign key fails.
    let corrupt_database = {
        let text = String::from_utf8(database.clone()).unwrap();
        let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
        let at = lines
            .iter()
            .position(|l| l.contains("\"table\":\"retention_removals\""))
            .unwrap();
        let columns: Value = serde_json::from_str(&lines[at]).unwrap();
        let width = columns["columns"].as_array().unwrap().len();
        let mut row: Vec<Value> = vec![json!({ "t": "x" }); width];
        for (i, column) in columns["columns"].as_array().unwrap().iter().enumerate() {
            row[i] = match column.as_str().unwrap() {
                "run_id" => json!({ "t": "missing-run" }),
                "seq" | "at" | "size_bytes" => json!({ "i": 1 }),
                "outcome" => json!({ "t": "removed" }),
                _ => json!({ "t": "x" }),
            };
        }
        lines.insert(at + 1, json!({ "row": row }).to_string());
        let end = lines.len() - 1;
        let mut trailer: Value = serde_json::from_str(&lines[end]).unwrap();
        trailer["rows"] = json!(trailer["rows"].as_u64().unwrap() + 1);
        lines[end] = trailer.to_string();
        let mut out = lines.join("\n");
        out.push('\n');
        out.into_bytes()
    };
    cases.push((
        "corrupt database",
        archive_of(&configuration, &corrupt_database, 2, 25),
        "storage.database",
    ));

    let document = station.document();
    let backups = station.backups.list().unwrap();
    for (name, bytes, expected) in cases {
        for restore in [false, true] {
            let report = station.upload(&bytes, restore);
            assert!(report.error.is_some(), "{name} accepted");
            let text = format!("{} {}", code(&report).unwrap(), detail(&report));
            assert!(text.contains(expected), "{name}: {text}");
            assert!(report.restored.is_none(), "{name}");
            assert_eq!(
                station.document(),
                document,
                "{name}: configuration changed"
            );
            assert_eq!(
                runs(&station.database),
                vec!["current"],
                "{name}: database changed"
            );
            assert_eq!(
                station.backups.list().unwrap(),
                backups,
                "{name}: backups changed"
            );
            assert!(station.staging_is_empty(), "{name}: staging left");
        }
    }
}

// --- Older versions --------------------------------------------------------------------------

#[test]
fn an_older_backup_is_migrated_on_restore() {
    let station = fixture();
    let dir = tempfile::tempdir().unwrap();
    let database = old_export(dir.path(), 18, &["old-run"]);
    let configuration = serde_json::to_vec(&json!({
        "schemaVersion": 1,
        "network": { "allowUnauthenticatedRemote": true, "allowedClientNetworks": [] },
        "storage": { "minFreeMib": 4096 }
    }))
    .unwrap();
    let report = station.upload(&archive_of(&configuration, &database, 1, 18), true);
    assert_eq!(report.error, None, "{report:?}");
    let verified = report.verified.unwrap();
    assert!(verified.configuration_migrated && verified.database_migrated);
    assert_eq!(verified.database_schema_version, 18);
    assert_eq!(runs(&station.database), vec!["old-run"]);
    assert_eq!(station.document()["storage"]["minFreeMib"], json!(4096));
    assert_eq!(station.database.info().schema_version, Some(25));
}

// --- Rollback --------------------------------------------------------------------------------

#[test]
fn a_failure_in_the_middle_of_the_apply_rolls_back_to_the_previous_state() {
    for point in [FaultPoint::Configuration, FaultPoint::Database] {
        let station = fixture();
        insert_runs(&station.database, &["backed-up"]);
        station.set("storage", "minFreeMib", json!(100));
        let info = station.create();
        insert_runs(&station.database, &["current"]);
        station.set("storage", "minFreeMib", json!(200));
        let document = station.document();

        *lock(&station.backups.shared.fault) = Some(point);
        station.backups.request_restore(&info.id, true).unwrap();
        assert!(station.backups.run_queued_blocking());
        let report = station.backups.status().last.unwrap();
        assert_eq!(
            code(&report),
            Some("storage.backup_restore_failed"),
            "{point:?}"
        );
        assert_eq!(station.document(), document, "{point:?}");
        assert_eq!(
            runs(&station.database),
            vec!["backed-up", "current"],
            "{point:?}"
        );
        assert!(station.database.integrity_blocking().unwrap().ok);
        let events: Vec<BackupEvent> =
            std::iter::from_fn(|| station.events.try_recv().map(|d| d.event)).collect();
        assert!(events.iter().any(|e| matches!(
            e,
            BackupEvent::RestoreFailed {
                rolled_back: true,
                ..
            }
        )));
    }
}

// --- Content ---------------------------------------------------------------------------------

#[test]
fn an_archive_holds_the_settings_and_the_database_and_nothing_else() {
    let station = fixture();
    for (dir, name) in [
        ("products", "image.png"),
        ("recordings", "pass.iq"),
        ("derived", "x.png"),
    ] {
        fs::create_dir_all(station.data.join(dir)).unwrap();
        fs::write(station.data.join(dir).join(name), b"RECEIVED-FILE-MARKER").unwrap();
    }
    fs::write(station.data.join("auth.sqlite"), b"CREDENTIAL-MARKER").unwrap();
    insert_runs(&station.database, &["one"]);
    let info = station.create();
    let path = station.backups.path_of(&info.id).unwrap();
    let staging = station.data.join("inspect");
    fs::create_dir_all(&staging).unwrap();
    let extracted = archive::read(&path, &Limits::default(), &staging).unwrap();
    let names: Vec<&str> = extracted.entries.iter().map(|e| e.name).collect();
    assert_eq!(names, [MANIFEST_ENTRY, CONFIGURATION_ENTRY, DATABASE_ENTRY]);
    let database = fs::read_to_string(&extracted.database).unwrap();
    let configuration = fs::read_to_string(&extracted.configuration).unwrap();
    for text in [&database, &configuration] {
        assert!(!text.contains("MARKER"));
        assert!(!text.to_lowercase().contains("password_hash"));
    }
    assert!(database.contains("\"table\":\"retention_runs\""));
    let tables: Vec<String> = database
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter_map(|v| v["table"].as_str().map(str::to_owned))
        .collect();
    assert!(
        !tables
            .iter()
            .any(|t| (t.contains("user") && t != "user_ui_preferences") || t.contains("session"))
    );
    // Every secret field is absent (none exists yet; the mechanism is tested in swr-config).
    let document: Value = serde_json::from_str(&configuration).unwrap();
    for field in swr_config::fields().iter().filter(|f| f.secret) {
        let (section, option) = field.key.split_once('.').unwrap();
        assert!(document[section].get(option).is_none(), "{}", field.key);
    }
    let manifest = Manifest::parse(&extracted.manifest).unwrap();
    assert_eq!(manifest.database_engine, "sqlite");
    assert_eq!(
        manifest.configuration_schema_version,
        swr_config::SCHEMA_VERSION
    );
    assert_eq!(manifest.database_schema_version, 25);
}

// --- Schedule, kept count, requests ----------------------------------------------------------

#[test]
fn automatic_backups_follow_the_interval_and_the_kept_count() {
    let station = fixture();
    station.set("storage", "backupKeep", json!(2));
    let manual = station.create();
    let made: Vec<BackupInfo> = (0..3)
        .map(|_| {
            station
                .backups
                .create_blocking(BackupKind::Automatic)
                .unwrap()
        })
        .collect();
    let list = station.backups.list().unwrap();
    let automatic: Vec<&str> = list
        .iter()
        .filter(|b| b.kind == BackupKind::Automatic)
        .map(|b| b.id.as_str())
        .collect();
    assert_eq!(automatic.len(), 2);
    assert!(
        !automatic.contains(&made[0].id.as_str()),
        "the oldest is removed"
    );
    assert!(
        list.iter().any(|b| b.id == manual.id),
        "manual backups are kept"
    );

    let now = SystemTime::now();
    lock(&station.backups.shared.state).last_automatic = Some(now - Duration::from_hours(25));
    assert!(station.backups.automatic_due(now));
    lock(&station.backups.shared.state).last_automatic = Some(now - Duration::from_hours(1));
    assert!(!station.backups.automatic_due(now));
    station.set("storage", "backupIntervalHours", json!(0));
    assert!(
        !station
            .backups
            .automatic_due(now + Duration::from_secs(1 << 30))
    );
    assert_eq!(station.backups.status().next_automatic, None);
}

#[test]
fn the_scheduler_postpones_the_automatic_backup_while_the_station_is_busy() {
    let station = fixture();
    let threads = ThreadManager::new();
    let bus = EventBus::new();
    let events = bus.subscribe(16);
    let backups = Backups::start(
        station.database.clone(),
        Arc::clone(&station.config),
        BackupOptions {
            data_dir: station.data.clone(),
            app_version: "test-1".into(),
            limits: Limits::default(),
            busy: Arc::new(|| true),
            events: bus,
        },
        &threads,
    )
    .unwrap();
    lock(&backups.shared.state).last_automatic = Some(SystemTime::UNIX_EPOCH);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !backups.status().postponed && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(backups.status().postponed);
    assert_eq!(
        events.try_recv().map(|d| d.event),
        Some(BackupEvent::Postponed)
    );
    assert!(backups.list().unwrap().is_empty());
    assert!(backups.shutdown(Duration::from_secs(5)));
}

#[test]
fn one_operation_at_a_time_and_unknown_identifiers_are_refused() {
    let station = fixture();
    station.backups.request_create().unwrap();
    assert_eq!(station.backups.request_create(), Err(BackupError::Busy));
    assert!(matches!(
        station.backups.begin_upload(),
        Err(BackupError::Busy)
    ));
    assert!(station.backups.run_queued_blocking());
    let id = station.backups.list().unwrap()[0].id.clone();

    let slot = station.backups.begin_upload().unwrap();
    assert_eq!(station.backups.request_verify(&id), Err(BackupError::Busy));
    assert_eq!(station.backups.delete(&id), Err(BackupError::Busy));
    assert_eq!(station.backups.status().queued, Some(JobKind::Upload));
    drop(slot);
    assert_eq!(station.backups.status().queued, None);
    let slot = station.backups.begin_upload().unwrap();
    assert_eq!(
        slot.submit(true, false),
        Err(BackupError::ConfirmationRequired)
    );
    assert_eq!(station.backups.status().queued, None);

    for bad in ["../x", "backup-20261125T135000Z-manual/../../etc", ""] {
        assert_eq!(station.backups.path_of(bad), Err(BackupError::NotFound));
        assert_eq!(
            station.backups.request_verify(bad),
            Err(BackupError::NotFound)
        );
    }
    station.backups.delete(&id).unwrap();
    assert!(station.backups.list().unwrap().is_empty());
    assert_eq!(station.backups.delete(&id), Err(BackupError::NotFound));
}

// --- Robustness of the reader ----------------------------------------------------------------

/// The body of the fuzz target `backup_archive`, over deterministic mutations of a valid archive:
/// the reader never panics and never accepts a changed archive.
#[test]
fn the_reader_survives_mutated_archives() {
    let station = fixture();
    insert_runs(&station.database, &["one"]);
    let info = station.create();
    let bytes = fs::read(station.backups.path_of(&info.id).unwrap()).unwrap();
    let staging = station.data.join("fuzz");
    let mut seed: u64 = 0x5eed;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for round in 0..300 {
        let mut mutated = bytes.clone();
        match round % 3 {
            0 => {
                let at = usize::try_from(next()).unwrap() % mutated.len();
                mutated[at] = mutated[at].wrapping_add(1 + (next() % 255) as u8);
            }
            1 => mutated.truncate(usize::try_from(next()).unwrap() % mutated.len()),
            _ => {
                let at = usize::try_from(next()).unwrap() % mutated.len();
                mutated.insert(at, (next() & 0xff) as u8);
            }
        }
        let _ = fs::remove_dir_all(&staging);
        fs::create_dir_all(&staging).unwrap();
        let result = archive::read_from(
            mutated.as_slice(),
            mutated.len() as u64,
            &Limits::default(),
            &staging,
        );
        assert!(result.is_err(), "round {round} accepted a changed archive");
        let _ = Manifest::parse(&mutated);
    }
    let mut file = fs::File::create(station.data.join("copy.swrbak")).unwrap();
    file.write_all(&bytes).unwrap();
}

// --- Sample archives -------------------------------------------------------------------------

/// The archives of `tests/data/backup/` and what a verification says of each: written again with
/// `SWR_UPDATE_SAMPLES=1`, read from the files otherwise. `valid.swrbak` was made by the version
/// that wrote it: once the schemas move on, it is the older backup a restore migrates.
fn sample_cases(station: &Fixture) -> Vec<(&'static str, Vec<u8>, Option<&'static str>)> {
    let info = station.create();
    let (configuration, database) = contents_of(station, &info);
    // The samples are committed: no path of the machine that wrote them.
    let configuration = {
        let mut value: Value = serde_json::from_slice(&configuration).unwrap();
        value["general"]["dataDir"] = json!("/var/lib/satwebreceiver");
        serde_json::to_vec_pretty(&value).unwrap()
    };
    let manifest = manifest_for(&configuration, &database, 2, 25);
    let mut traversal = vec![
        part(MANIFEST_ENTRY, 0, &manifest),
        part(CONFIGURATION_ENTRY, 1, &configuration),
        part(DATABASE_ENTRY, 1, &database),
    ];
    traversal[1].name = "../configuration.json".to_owned();
    let mut bomb = part(DATABASE_ENTRY, 1, &vec![b'{'; 4 << 20]);
    bomb.size = Some(64);
    let valid = archive_of(&configuration, &database, 2, 25);
    vec![
        ("valid.swrbak", valid.clone(), None),
        (
            "traversal.swrbak",
            craft(ARCHIVE_VERSION, &traversal),
            Some("entry_not_allowed"),
        ),
        (
            "extra-entry.swrbak",
            craft(
                ARCHIVE_VERSION,
                &[
                    part(MANIFEST_ENTRY, 0, &manifest),
                    part(CONFIGURATION_ENTRY, 1, &configuration),
                    part(DATABASE_ENTRY, 1, &database),
                    part("payload.sh", 0, b"#!/bin/sh\n"),
                ],
            ),
            Some("entry_not_allowed"),
        ),
        (
            "compression-bomb.swrbak",
            craft(
                ARCHIVE_VERSION,
                &[
                    part(MANIFEST_ENTRY, 0, &manifest),
                    part(CONFIGURATION_ENTRY, 1, &configuration),
                    bomb,
                ],
            ),
            Some("too_large"),
        ),
        (
            "truncated.swrbak",
            valid[..valid.len() / 2].to_vec(),
            Some("truncated"),
        ),
        (
            "wrong-type.swrbak",
            b"PK\x03\x04\x14\x00 not a backup".to_vec(),
            Some("wrong_type"),
        ),
        (
            "newer-archive.swrbak",
            craft(ARCHIVE_VERSION + 1, &[part(MANIFEST_ENTRY, 0, &manifest)]),
            Some("archive format 2"),
        ),
        (
            "newer-database.swrbak",
            archive_of(&configuration, &database, 2, 999),
            Some("database schema 999"),
        ),
    ]
}

#[test]
fn the_sample_archives_give_their_documented_result() {
    let station = fixture();
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/backup");
    let cases = sample_cases(&station);
    if std::env::var_os("SWR_UPDATE_SAMPLES").is_some() {
        fs::create_dir_all(&directory).unwrap();
        for (name, bytes, _) in &cases {
            fs::write(directory.join(name), bytes).unwrap();
        }
    }
    for (name, _, expected) in cases {
        let bytes = fs::read(directory.join(name)).unwrap_or_else(|e| {
            panic!("sample {name} is missing ({e}); run with SWR_UPDATE_SAMPLES=1")
        });
        let report = station.upload(&bytes, false);
        match expected {
            None => assert_eq!(report.error, None, "{name}"),
            Some(detail) => {
                let text = format!(
                    "{} {}",
                    code(&report).unwrap_or("accepted"),
                    self::detail(&report)
                );
                assert!(text.contains(detail), "{name}: {text}");
            }
        }
    }
}
