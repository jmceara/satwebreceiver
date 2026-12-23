// SPDX-License-Identifier: GPL-3.0-or-later

//! Saving through the manager with a store: atomic write under injected faults, previous good
//! copy, serialized and stale saves, external modification and reload, leftovers, permissions.

// Test helpers outside `#[test]` functions may unwrap and panic.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::fs;
use std::path::Path;
use std::sync::Arc;

use swr_config::{
    Applied, ConfigManager, ConfigStore, Outcome, Settings, Validator, WriteStep, open,
};
use swr_core::EventBus;

/// A data directory with a configuration file named the default way.
struct Station {
    dir: tempfile::TempDir,
}

impl Station {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn data_dir(&self) -> &Path {
        self.dir.path()
    }

    fn main(&self) -> std::path::PathBuf {
        self.dir.path().join("satwebreceiver.json")
    }

    fn open(&self) -> (ConfigManager, Outcome) {
        let validator = Validator::default();
        let opened = open(&self.main(), self.data_dir(), &validator).unwrap();
        let manager =
            ConfigManager::with_store(opened.settings, EventBus::new(), validator, opened.store);
        (manager, opened.outcome)
    }

    /// The document of the main file, checked the way a start checks it.
    fn document_on_disk(&self) -> Settings {
        let opened = open(&self.main(), self.data_dir(), &Validator::default()).unwrap();
        assert!(
            matches!(opened.outcome, Outcome::Loaded),
            "the main file must be valid: {:?}",
            opened.outcome
        );
        opened.settings
    }

    fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

fn with_port(manager: &ConfigManager, port: u16) -> Settings {
    let mut settings = manager.snapshot().settings().clone();
    settings.network.port = port;
    settings
}

fn store(manager: &ConfigManager) -> &ConfigStore {
    manager.store().unwrap()
}

#[test]
fn the_first_save_creates_the_file_and_later_saves_keep_the_previous_good_copy() {
    let station = Station::new();
    let (manager, outcome) = station.open();
    assert_eq!(outcome, Outcome::Missing);
    assert!(!station.main().exists(), "a first start writes nothing");

    let first = with_port(&manager, 9001);
    manager
        .apply(manager.snapshot().revision(), first.clone())
        .unwrap();
    assert_eq!(station.document_on_disk(), first);
    assert!(!store(&manager).names().previous().exists());

    let in_use_before = fs::read(station.main()).unwrap();
    let second = with_port(&manager, 9002);
    manager
        .apply(manager.snapshot().revision(), second.clone())
        .unwrap();
    assert_eq!(station.document_on_disk(), second);
    assert_eq!(
        fs::read(store(&manager).names().previous()).unwrap(),
        in_use_before,
        "the previous good copy is the document in use before the save"
    );
    assert_eq!(
        station.files(),
        ["satwebreceiver.json", "satwebreceiver.previous.json"]
    );
}

#[test]
fn an_identical_document_writes_nothing() {
    let station = Station::new();
    let (manager, _) = station.open();
    let settings = manager.snapshot().settings().clone();
    let applied = manager
        .apply(manager.snapshot().revision(), settings)
        .unwrap();
    assert!(matches!(applied, Applied::Unchanged(_)));
    assert!(!station.main().exists());
}

#[test]
fn no_injected_fault_leaves_a_partial_main_file() {
    for step in [
        WriteStep::BeforeFlush,
        WriteStep::BeforePreviousCopy,
        WriteStep::BeforeRename,
        WriteStep::AfterRename,
    ] {
        let station = Station::new();
        let (manager, _) = station.open();
        let old = with_port(&manager, 9100);
        manager
            .apply(manager.snapshot().revision(), old.clone())
            .unwrap();
        let revision = manager.snapshot().revision();

        store(&manager).inject_fault(step);
        let new = with_port(&manager, 9200);
        let error = manager.apply(revision, new.clone()).unwrap_err();
        assert_eq!(error.code(), "config.write_failed", "{step:?}");

        // The snapshot is replaced only after the file is durable.
        assert_eq!(manager.snapshot().revision(), revision, "{step:?}");
        assert_eq!(manager.snapshot().settings(), &old, "{step:?}");
        // The main file is a complete document that validates: the old one, or the new one
        // when the failure came after the rename.
        let on_disk = station.document_on_disk();
        if step == WriteStep::AfterRename {
            assert_eq!(on_disk, new, "{step:?}");
        } else {
            assert_eq!(on_disk, old, "{step:?}");
        }
        // No temporary file is left behind.
        assert!(
            station.files().iter().all(|name| !name.contains(".tmp-")),
            "{step:?}: {:?}",
            station.files()
        );

        // The store is still usable: the same revision saves on the next attempt.
        manager.apply(revision, new.clone()).unwrap();
        assert_eq!(station.document_on_disk(), new, "{step:?}");
    }
}

#[test]
fn a_stale_revision_is_refused_and_the_file_is_untouched() {
    let station = Station::new();
    let (manager, _) = station.open();
    let old = manager.snapshot().revision();
    manager.apply(old, with_port(&manager, 9300)).unwrap();
    let written = fs::read(station.main()).unwrap();
    let error = manager.apply(old, with_port(&manager, 9400)).unwrap_err();
    assert_eq!(error.code(), "config.stale_revision");
    assert_eq!(fs::read(station.main()).unwrap(), written);
}

#[test]
fn concurrent_saves_never_overwrite_a_newer_document() {
    let station = Station::new();
    let (manager, _) = station.open();
    let manager = Arc::new(manager);
    let start = manager.snapshot().revision();
    let writers: Vec<_> = (0..8_u16)
        .map(|i| {
            let manager = Arc::clone(&manager);
            std::thread::spawn(move || {
                let mut settings = manager.snapshot().settings().clone();
                settings.network.port = 10_000 + i;
                manager.apply(start, settings).is_ok()
            })
        })
        .collect();
    let succeeded = writers
        .into_iter()
        .map(|w| w.join().unwrap())
        .filter(|ok| *ok)
        .count();
    assert_eq!(succeeded, 1, "only one save of the same revision wins");
    assert_eq!(
        &station.document_on_disk(),
        manager.snapshot().settings(),
        "the file holds the document in memory"
    );
}

#[test]
fn an_external_change_is_refused_and_a_valid_one_is_applied_by_reload() {
    let station = Station::new();
    let (manager, _) = station.open();
    manager
        .apply(manager.snapshot().revision(), with_port(&manager, 9500))
        .unwrap();

    // An operator edits the file by hand.
    let mut edited = manager.snapshot().settings().clone();
    edited.network.port = 9600;
    fs::write(station.main(), edited.to_json().unwrap()).unwrap();
    let error = manager
        .apply(manager.snapshot().revision(), with_port(&manager, 9700))
        .unwrap_err();
    assert_eq!(error.code(), "config.external_change");
    assert_eq!(station.document_on_disk(), edited, "not overwritten");

    let before = manager.snapshot().revision();
    let Applied::Changed { revision, .. } = manager.reload().unwrap() else {
        panic!("the edited file differs from the snapshot");
    };
    assert_ne!(revision, before);
    assert_eq!(manager.snapshot().settings(), &edited);
    // After the reload the file is known again and saves work.
    manager
        .apply(manager.snapshot().revision(), with_port(&manager, 9800))
        .unwrap();
    assert_eq!(station.document_on_disk().network.port, 9800);
}

#[test]
fn reload_rejects_an_invalid_file_without_changing_the_snapshot() {
    let station = Station::new();
    let (manager, _) = station.open();
    manager
        .apply(manager.snapshot().revision(), with_port(&manager, 9900))
        .unwrap();
    let snapshot = manager.snapshot();
    for bad in ["{\"network\": {\"port\": 0}}", "{", ""] {
        fs::write(station.main(), bad).unwrap();
        assert!(manager.reload().is_err(), "{bad:?}");
        assert_eq!(manager.snapshot(), snapshot, "{bad:?}");
        assert_eq!(
            fs::read_to_string(station.main()).unwrap(),
            bad,
            "untouched"
        );
    }
    // The invalid file is still unknown: a save does not overwrite it.
    let error = manager
        .apply(manager.snapshot().revision(), with_port(&manager, 9901))
        .unwrap_err();
    assert_eq!(error.code(), "config.external_change");
}

#[test]
fn a_file_created_beside_a_first_start_is_an_external_change() {
    let station = Station::new();
    let (manager, _) = station.open();
    fs::write(station.main(), "{}").unwrap();
    let error = manager
        .apply(manager.snapshot().revision(), with_port(&manager, 9001))
        .unwrap_err();
    assert_eq!(error.code(), "config.external_change");
    assert_eq!(fs::read_to_string(station.main()).unwrap(), "{}");
}

#[test]
fn leftover_temporary_files_are_removed_at_startup() {
    let station = Station::new();
    fs::write(
        station.data_dir().join(".satwebreceiver.json.tmp-4242-0"),
        b"{\"partial",
    )
    .unwrap();
    fs::write(station.data_dir().join("unrelated.tmp"), b"x").unwrap();
    let opened = open(&station.main(), station.data_dir(), &Validator::default()).unwrap();
    assert!(
        opened
            .notes
            .iter()
            .any(|n| n.message.contains(".satwebreceiver.json.tmp-4242-0"))
    );
    assert_eq!(station.files(), ["unrelated.tmp"]);
}

#[cfg(unix)]
#[test]
fn the_file_and_the_previous_good_copy_are_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let station = Station::new();
    let (manager, _) = station.open();
    manager
        .apply(manager.snapshot().revision(), with_port(&manager, 9001))
        .unwrap();
    manager
        .apply(manager.snapshot().revision(), with_port(&manager, 9002))
        .unwrap();
    for path in [station.main(), store(&manager).names().previous()] {
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{}", path.display());
    }
}

#[test]
fn a_manager_without_store_works_in_memory_and_reload_changes_nothing() {
    let manager = ConfigManager::new(Settings::default(), EventBus::new());
    let revision = manager.snapshot().revision();
    assert_eq!(manager.reload().unwrap(), Applied::Unchanged(revision));
    assert!(manager.store().is_none());
}

/// Task 311: the alert rules and noise settings survive the atomic write unchanged.
#[test]
fn the_alerts_section_round_trips_through_the_file() {
    let station = Station::new();
    let (manager, _) = station.open();
    let mut settings = manager.snapshot().settings().clone();
    let rule = settings.alerts.rules.get_mut("high-temperature").unwrap();
    rule.enabled = true;
    rule.threshold = Some(swr_config::Real(72.25));
    settings.alerts.rules.remove("no-products");
    settings.alerts.noise.quiet_periods = vec![swr_config::AlertQuietPeriod {
        from: "22:00".to_owned(),
        to: "07:00".to_owned(),
        days: vec!["fri".to_owned()],
    }];
    manager
        .apply(manager.snapshot().revision(), settings.clone())
        .unwrap();
    assert_eq!(station.document_on_disk(), settings);
}
