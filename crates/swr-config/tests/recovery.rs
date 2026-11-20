// SPDX-License-Identifier: GPL-3.0-or-later

//! Load-and-recover at startup: every kind of invalid file, with and without a valid previous
//! good copy; the preserved file, the document in use, the state and the recovery record.

// Test helpers outside `#[test]` functions may unwrap and panic.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};

use swr_config::{
    ConfigManager, Fallback, Finding, MAX_PRESERVED_INVALID, Opened, Outcome, RECOVERED_STATE_CODE,
    RecoveryRecord, Settings, Severity, Validator, open,
};
use swr_core::{EventBus, StandardState};

fn samples_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/config/invalid")
}

/// The kinds of invalid file of the matrix, with what the record must say.
fn invalid_files() -> Vec<(&'static str, Vec<u8>, Finding)> {
    let sample = |name: &str| fs::read(samples_dir().join(name)).unwrap();
    let valid = valid_document(9000, Path::new("/unused"));
    let truncated = valid.as_bytes()[..valid.len() / 2].to_vec();
    vec![
        ("empty", Vec::new(), Finding::Empty),
        ("white space", b"  \n\t".to_vec(), Finding::Empty),
        ("truncated", truncated, Finding::Malformed),
        ("not JSON", sample("malformed.json"), Finding::Malformed),
        (
            "not UTF-8",
            vec![0xff, 0xfe, 0x00, 0x7b],
            Finding::Malformed,
        ),
        (
            "fails validation",
            sample("port-zero.json"),
            Finding::Invalid,
        ),
        ("unknown key", sample("unknown-key.json"), Finding::Invalid),
        (
            "newer schema version",
            sample("future-schema-version.json"),
            Finding::NewerVersion,
        ),
    ]
}

/// A complete valid document with the given port, its data directory inside the test directory.
fn valid_document(port: u16, data_dir: &Path) -> String {
    let mut settings = Settings::default();
    settings.network.port = port;
    settings.general.data_dir = data_dir.to_path_buf();
    settings.to_json().unwrap()
}

struct Station {
    dir: tempfile::TempDir,
}

impl Station {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn main(&self) -> PathBuf {
        self.path("satwebreceiver.json")
    }

    fn open(&self) -> Opened {
        open(&self.main(), self.dir.path(), &Validator::default()).unwrap()
    }

    fn preserved(&self) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = fs::read_dir(self.dir.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("satwebreceiver.invalid-")
            })
            .collect();
        found.sort();
        found
    }
}

fn record(opened: &Opened) -> &RecoveryRecord {
    match &opened.outcome {
        Outcome::Recovered(record) => record,
        other => panic!("expected a recovery, got {other:?}"),
    }
}

#[test]
fn every_invalid_file_is_preserved_and_replaced_by_the_previous_good_copy() {
    for (case, bytes, finding) in invalid_files() {
        let station = Station::new();
        let good = valid_document(9123, station.dir.path());
        fs::write(station.path("satwebreceiver.previous.json"), &good).unwrap();
        fs::write(station.main(), &bytes).unwrap();

        let opened = station.open();
        let record = record(&opened);
        assert_eq!(record.found, finding, "{case}");
        assert_eq!(record.used, Fallback::PreviousGood, "{case}");
        assert!(record.main_rewritten, "{case}");
        assert!(!record.errors.is_empty(), "{case}");

        // The invalid file is preserved byte for byte under its documented name.
        let preserved = station.preserved();
        assert_eq!(preserved.len(), 1, "{case}");
        assert_eq!(fs::read(&preserved[0]).unwrap(), bytes, "{case}");
        let name = preserved[0].file_name().unwrap().to_string_lossy();
        assert_eq!(
            record.preserved_file.as_deref(),
            Some(name.as_ref()),
            "{case}"
        );
        assert!(name.ends_with("Z.json"), "{case}: {name}");

        // The document in use is the previous good copy, written as the main file.
        assert_eq!(opened.settings.network.port, 9123, "{case}");
        assert_eq!(fs::read_to_string(station.main()).unwrap(), good, "{case}");
        assert_eq!(opened.text.as_deref(), Some(good.as_str()), "{case}");

        // Reported: a warning note, the Warning state and the record file.
        assert!(
            opened
                .notes
                .iter()
                .any(|n| n.severity == Severity::Warning && n.message.contains(name.as_ref())),
            "{case}"
        );
        let StandardState::Warning(reason) = opened.store.state() else {
            panic!("{case}: expected the Warning state");
        };
        assert_eq!(reason.code(), RECOVERED_STATE_CODE, "{case}");
        assert!(
            station.path("satwebreceiver.recovery.json").exists(),
            "{case}"
        );

        // The next start is clean: the main file is valid, the record is still pending.
        let next = station.open();
        assert_eq!(next.outcome, Outcome::Loaded, "{case}");
        assert_eq!(next.store.recovery_records().len(), 1, "{case}");
    }
}

#[test]
fn without_a_valid_previous_copy_the_defaults_are_used() {
    for previous in [None, Some(b"{\"network\": {\"port\": 0}}".to_vec())] {
        for (case, bytes, finding) in invalid_files() {
            let station = Station::new();
            if let Some(previous) = &previous {
                fs::write(station.path("satwebreceiver.previous.json"), previous).unwrap();
            }
            fs::write(station.main(), &bytes).unwrap();

            let opened = station.open();
            let record = record(&opened);
            assert_eq!(record.found, finding, "{case}");
            assert_eq!(record.used, Fallback::Defaults, "{case}");

            // The defaults keep the secure network settings and this run's data directory.
            let mut expected = Settings::default();
            expected.general.data_dir = station.dir.path().to_path_buf();
            assert_eq!(opened.settings, expected, "{case}");
            assert!(opened.settings.network.listen_address.is_unspecified());
            assert_eq!(
                fs::read_to_string(station.main()).unwrap(),
                format!("{}\n", expected.to_json().unwrap()),
                "{case}"
            );
            assert_eq!(fs::read(&station.preserved()[0]).unwrap(), bytes, "{case}");
            if let Some(previous) = &previous {
                // An invalid previous copy is reported and left untouched.
                assert_eq!(
                    &fs::read(station.path("satwebreceiver.previous.json")).unwrap(),
                    previous
                );
                assert!(
                    opened
                        .notes
                        .iter()
                        .any(|n| n.message.contains("satwebreceiver.previous.json")),
                    "{case}"
                );
            }
            assert_eq!(station.open().outcome, Outcome::Loaded, "{case}");
        }
    }
}

#[test]
fn a_newer_version_is_reported_as_such_and_never_migrated_down() {
    let station = Station::new();
    let newer = b"{\"schemaVersion\": 99, \"future\": {\"x\": 1}}".to_vec();
    fs::write(station.main(), &newer).unwrap();
    let opened = station.open();
    let record = record(&opened);
    assert_eq!(record.found, Finding::NewerVersion);
    assert_eq!(record.errors[0].code, "config.unsupported_version");
    assert!(record.errors[0].message.contains("newer version"));
    assert!(record.summary().contains("newer version"));
    assert_eq!(fs::read(&station.preserved()[0]).unwrap(), newer);
}

#[test]
fn validation_errors_are_listed_one_by_one_in_the_record() {
    let station = Station::new();
    fs::copy(samples_dir().join("several-errors.json"), station.main()).unwrap();
    let opened = station.open();
    let record = record(&opened);
    assert_eq!(record.found, Finding::Invalid);
    assert!(record.errors.len() > 1, "{:?}", record.errors);
    assert!(record.errors.iter().all(|e| e.code.starts_with("config.")));
    assert!(record.errors.iter().all(|e| !e.path.is_empty()));
}

#[test]
fn a_missing_file_is_not_a_recovery() {
    let station = Station::new();
    let opened = station.open();
    assert_eq!(opened.outcome, Outcome::Missing);
    assert_eq!(opened.text, None);
    assert_eq!(opened.store.state(), StandardState::Available);
    assert!(opened.notes.iter().all(|n| n.severity == Severity::Info));
    assert_eq!(opened.settings.general.data_dir, station.dir.path());
    assert!(!station.main().exists());
    assert!(!station.path("satwebreceiver.recovery.json").exists());
}

#[test]
fn a_valid_file_is_loaded_unchanged() {
    let station = Station::new();
    let text = valid_document(9555, station.dir.path());
    fs::write(station.main(), &text).unwrap();
    let opened = station.open();
    assert_eq!(opened.outcome, Outcome::Loaded);
    assert_eq!(opened.settings.network.port, 9555);
    assert_eq!(fs::read_to_string(station.main()).unwrap(), text);
    assert_eq!(opened.store.state(), StandardState::Available);
}

#[test]
fn a_version_1_file_is_preserved_and_written_back_without_the_removed_options() {
    let station = Station::new();
    let original =
        fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/config/v1.json"))
            .unwrap();
    // The sample names an absolute data directory that need not exist; only the network matters.
    let mut document: serde_json::Value = serde_json::from_slice(&original).unwrap();
    document["general"]["dataDir"] = station.dir.path().to_string_lossy().into_owned().into();
    let original = serde_json::to_vec_pretty(&document).unwrap();
    fs::write(station.main(), &original).unwrap();

    let opened = station.open();
    assert_eq!(opened.outcome, Outcome::Migrated { from: 1 });
    assert_eq!(opened.settings.network.port, 9100);
    assert_eq!(opened.settings.network.allowed_hosts, ["receiver.local"]);
    // The original is kept byte for byte under its version name.
    assert_eq!(
        fs::read(station.path("satwebreceiver.v1.json")).unwrap(),
        original
    );
    // The main file is the migrated document: version 2, without the two options.
    let written: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(station.main()).unwrap()).unwrap();
    assert_eq!(written["schemaVersion"], 2);
    let network = written["network"].as_object().unwrap();
    assert!(!network.contains_key("allowUnauthenticatedRemote"));
    assert!(!network.contains_key("allowedClientNetworks"));
    assert_eq!(network["listenAddress"], "0.0.0.0");
    assert_eq!(network["port"], 9100);
    assert_eq!(
        network["allowedHosts"],
        serde_json::json!(["receiver.local"])
    );
    assert_eq!(
        opened.text.as_deref(),
        Some(fs::read_to_string(station.main()).unwrap().as_str())
    );
    // The next start reads a current file.
    assert_eq!(station.open().outcome, Outcome::Loaded);
}

#[test]
fn the_record_survives_restarts_until_acknowledged() {
    let station = Station::new();
    fs::write(station.main(), b"{").unwrap();
    let first = station.open();
    assert_eq!(first.store.recovery_records().len(), 1);
    drop(first);

    fs::write(station.main(), b"").unwrap();
    let second = station.open();
    let records = second.store.recovery_records();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].found, Finding::Malformed);
    assert_eq!(records[1].found, Finding::Empty);

    // Acknowledged through the manager, as the API of task 034 will do.
    let manager = ConfigManager::with_store(
        second.settings,
        EventBus::new(),
        Validator::default(),
        second.store,
    );
    let store = manager.store().unwrap();
    store.acknowledge_recovery().unwrap();
    assert_eq!(store.recovery_records(), []);
    assert_eq!(store.state(), StandardState::Available);
    assert!(!station.path("satwebreceiver.recovery.json").exists());
    assert_eq!(station.open().store.recovery_records(), []);
    // The preserved files stay.
    assert_eq!(station.preserved().len(), 2);
}

#[test]
fn preserved_invalid_files_are_bounded_and_the_removal_is_reported() {
    let station = Station::new();
    for day in 1..=MAX_PRESERVED_INVALID {
        fs::write(
            station.path(&format!(
                "satwebreceiver.invalid-200001{day:02}T000000Z.json"
            )),
            b"old",
        )
        .unwrap();
    }
    fs::write(station.main(), b"{").unwrap();
    let opened = station.open();
    let preserved = station.preserved();
    assert_eq!(preserved.len(), MAX_PRESERVED_INVALID);
    assert!(
        !station
            .path("satwebreceiver.invalid-20000101T000000Z.json")
            .exists()
    );
    assert!(opened.notes.iter().any(|n| {
        n.message
            .contains("satwebreceiver.invalid-20000101T000000Z.json")
    }));
    // The file found at this start is among those kept.
    let name = record(&opened).preserved_file.clone().unwrap();
    assert!(station.path(&name).exists());
}

#[test]
fn a_corrupt_record_file_does_not_stop_the_start() {
    let station = Station::new();
    fs::write(station.path("satwebreceiver.recovery.json"), b"not json").unwrap();
    let opened = station.open();
    assert_eq!(opened.outcome, Outcome::Missing);
    assert!(
        opened
            .notes
            .iter()
            .any(|n| n.severity == Severity::Warning && n.message.contains("recovery record"))
    );
}

#[cfg(unix)]
#[test]
fn the_recovered_main_file_and_the_record_are_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let station = Station::new();
    fs::write(station.main(), b"{").unwrap();
    station.open();
    for name in ["satwebreceiver.json", "satwebreceiver.recovery.json"] {
        let mode = fs::metadata(station.path(name))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "{name}");
    }
}

#[cfg(unix)]
#[test]
fn an_unreadable_file_is_an_error_and_is_not_touched() {
    use std::os::unix::fs::PermissionsExt;
    let station = Station::new();
    fs::write(station.main(), b"{}").unwrap();
    fs::set_permissions(station.main(), fs::Permissions::from_mode(0o000)).unwrap();
    // Root reads the file anyway; the check only means something for an ordinary user.
    if fs::read(station.main()).is_ok() {
        return;
    }
    let error = open(&station.main(), station.dir.path(), &Validator::default()).unwrap_err();
    assert_eq!(error.code(), "config.read_failed");
    assert_eq!(station.preserved(), Vec::<PathBuf>::new());
}
