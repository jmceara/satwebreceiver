// SPDX-License-Identifier: GPL-3.0-or-later

//! Retention (task 171): with no policy nothing is removed; each criterion and selector selects
//! exactly the expected files, oldest first; the preview equals what a run removes and changes
//! nothing; protected files are never candidates; dependants and cache files go with their
//! original and the index is told; a failed removal keeps its reference and is recorded; an
//! interrupted run is closed at the next start and the next run finishes safely; disabling a
//! policy stops a run at the batch boundary; and the history is carried by the logical export.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use swr_config::{RetentionAction, RetentionArea, RetentionCriterion, RetentionPolicy};
use swr_core::{EventBus, StandardState, StopToken, ThreadManager};
use swr_storage::Area;
use swr_storage::ProductRemoved;
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::files::{self, FileReference};
use swr_storage::receptions::{self, NewReception, SourceKind};
use swr_storage::retention::{
    self, Outcome, PolicySet, Retention, RetentionEvent, RetentionOptions, Trigger,
};

const DAY: Duration = Duration::from_hours(24);

struct Station {
    _dir: tempfile::TempDir,
    root: PathBuf,
    database: Database,
    threads: ThreadManager,
    policies: Arc<Mutex<PolicySet>>,
    removed: EventBus<ProductRemoved>,
    events: EventBus<RetentionEvent>,
}

impl Station {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let threads = ThreadManager::new();
        let database = Database::open_config(
            &swr_config::Database::default(),
            &root,
            DatabaseOptions::default(),
            &threads,
            EventBus::new(),
        );
        assert_eq!(database.state(), StandardState::Running);
        Self {
            _dir: dir,
            root,
            database,
            threads,
            policies: Arc::new(Mutex::new(PolicySet {
                policies: BTreeMap::new(),
                interval: Duration::from_secs(3600),
            })),
            removed: EventBus::new(),
            events: EventBus::new(),
        }
    }

    fn directory(&self, area: Area) -> PathBuf {
        self.root.join(area.name())
    }

    fn options(&self, busy: retention::Busy) -> RetentionOptions {
        let root = self.root.clone();
        let policies = Arc::clone(&self.policies);
        RetentionOptions {
            directories: Arc::new(move |area: Area| root.join(area.name())),
            policies: Arc::new(move || policies.lock().unwrap().clone()),
            busy,
            removed: self.removed.clone(),
            events: self.events.clone(),
            compactor: None,
        }
    }

    fn retention(&self) -> Retention {
        Retention::new(self.database.clone(), self.options(Arc::new(|| false)))
    }

    fn set(&self, id: &str, policy: RetentionPolicy) {
        self.policies
            .lock()
            .unwrap()
            .policies
            .insert(id.to_owned(), policy);
    }

    /// A stored file: its content on disk (read-only, with its record for an original) and its
    /// reference, `age_days` old, stored a day ago.
    #[allow(clippy::needless_pass_by_value)]
    fn put(&self, file: File) -> String {
        let path = self.directory(file.area).join(&file.path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let bytes = vec![b'x'; usize::try_from(file.size).unwrap()];
        fs::write(&path, &bytes).unwrap();
        if file.area == Area::Products {
            fs::write(format!("{}.record", path.display()), b"record").unwrap();
        }
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions).unwrap();
        self.reference(&file)
    }

    fn reference(&self, file: &File) -> String {
        let now = SystemTime::now();
        let reference = FileReference {
            area: file.area,
            path: file.path.clone(),
            size: file.size,
            checksum: files::checksum_of(file.path.as_bytes()),
            layout_version: 1,
            satellite: file.satellite.clone(),
            plugin: "goes-hrit".to_owned(),
            product_type: file.kind.clone(),
            product_time: file
                .minutes_old
                .map_or(now - DAY * file.age_days, |minutes| {
                    now - Duration::from_secs(minutes * 60)
                }),
            time_from_reception: false,
            stored_at: file.stored_at.unwrap_or(now - DAY),
            reception: file.reception.clone(),
            parent_id: file.parent.clone(),
        };
        assert!(files::record_blocking(&self.database, &reference).unwrap());
        reference.id()
    }

    fn references(&self) -> BTreeSet<String> {
        let mut ids = BTreeSet::new();
        let mut after = String::new();
        loop {
            let page = swr_storage::index::references_after_blocking(&self.database, &after, 1000)
                .unwrap();
            if page.is_empty() {
                return ids;
            }
            after.clone_from(&page.last().unwrap().0);
            ids.extend(page.into_iter().map(|(id, _, _)| id));
        }
    }

    /// Every file under the data root with its checksum.
    fn disk(&self) -> BTreeMap<PathBuf, String> {
        fn walk(dir: &Path, out: &mut BTreeMap<PathBuf, String>) {
            for entry in fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else if !path.to_string_lossy().contains("metadata.sqlite") {
                    out.insert(path.clone(), files::checksum_of_file(&path).unwrap());
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(&self.root, &mut out);
        out
    }
}

impl Drop for Station {
    fn drop(&mut self) {
        let _ = self.database.shutdown(Duration::from_secs(5));
    }
}

#[derive(Clone)]
struct File {
    area: Area,
    path: String,
    size: u64,
    age_days: u32,
    satellite: Option<String>,
    kind: String,
    reception: Option<String>,
    parent: Option<String>,
    stored_at: Option<SystemTime>,
    /// An age in minutes, for a test of the age units: replaces `age_days` when set.
    minutes_old: Option<u64>,
}

fn product(name: &str, age_days: u32, size: u64) -> File {
    File {
        area: Area::Products,
        path: format!("goes-19/2026/11/01/image/{name}"),
        size,
        age_days,
        satellite: Some("goes-19".to_owned()),
        kind: "image".to_owned(),
        reception: None,
        parent: None,
        stored_at: None,
        minutes_old: None,
    }
}

fn policy(area: RetentionArea, criterion: RetentionCriterion) -> RetentionPolicy {
    RetentionPolicy {
        name: "test".to_owned(),
        enabled: true,
        action: RetentionAction::Delete,
        area,
        satellites: Vec::new(),
        product_types: Vec::new(),
        statuses: Vec::new(),
        rule: None,
        criterion,
        schedule: None,
    }
}

fn preview_ids(retention: &Retention, id: &str) -> Vec<String> {
    let (_, evaluation) = retention.preview_blocking(id, 0, 200).unwrap();
    evaluation.items.into_iter().map(|c| c.id).collect()
}

fn run(retention: &Retention, id: &str) -> retention::RunRecord {
    retention
        .run_now_blocking(id, Trigger::Manual, &StopToken::new())
        .unwrap()
}

#[test]
fn with_the_default_configuration_a_full_scheduler_cycle_removes_nothing() {
    let station = Station::new();
    for (i, age) in [400_u32, 100, 10, 1].into_iter().enumerate() {
        station.put(product(&format!("p{i}.png"), age, 100));
    }
    // A document with `retentionPolicies: {}` (task 431: the default one has the composite policies):
    // no policy at all, the shortest interval.
    *station.policies.lock().unwrap() = PolicySet::from_storage(&swr_config::Storage {
        retention_interval_minutes: 0,
        retention_policies: std::collections::BTreeMap::new(),
        ..swr_config::Storage::default()
    });
    assert!(station.policies.lock().unwrap().policies.is_empty());
    let before = (station.disk(), station.references());
    let retention = Retention::start(
        station.database.clone(),
        station.options(Arc::new(|| false)),
        &station.threads,
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(retention.status().state, StandardState::Stopped);
    assert!(retention.shutdown(Duration::from_secs(5)));
    assert_eq!((station.disk(), station.references()), before);
    assert!(
        retention::runs_blocking(&station.database, 10)
            .unwrap()
            .is_empty()
    );

    // A configured policy that is not enabled is never run by the scheduler either.
    let mut disabled = policy(RetentionArea::All, RetentionCriterion::MaxFiles(1));
    disabled.enabled = false;
    station.set("off", disabled);
    let retention = Retention::start(
        station.database.clone(),
        station.options(Arc::new(|| false)),
        &station.threads,
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(retention.status().state, StandardState::Stopped);
    let digest = {
        let set = station.policies.lock().unwrap();
        retention::policy_digest("off", &set.policies["off"])
    };
    assert!(matches!(
        retention.request_run("off", &digest),
        Err(retention::RetentionError::PolicyDisabled)
    ));
    assert!(retention.shutdown(Duration::from_secs(5)));
    assert_eq!((station.disk(), station.references()), before);
    assert!(
        retention::runs_blocking(&station.database, 10)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn each_criterion_selects_exactly_the_expected_files_oldest_first() {
    let station = Station::new();
    // Ages 50, 40, 30, 20, 10 days; 100 octets each.
    let ids: Vec<String> = [50_u32, 40, 30, 20, 10]
        .iter()
        .enumerate()
        .map(|(i, age)| station.put(product(&format!("f{i}.png"), *age, 100)))
        .collect();
    let retention = station.retention();

    station.set(
        "age",
        policy(RetentionArea::Products, RetentionCriterion::days(25)),
    );
    assert_eq!(preview_ids(&retention, "age"), ids[..3]);

    station.policies.lock().unwrap().policies.clear();
    station.set(
        "count",
        policy(RetentionArea::Products, RetentionCriterion::MaxFiles(2)),
    );
    assert_eq!(preview_ids(&retention, "count"), ids[..3]);
    let (_, evaluation) = retention.preview_blocking("count", 1, 1).unwrap();
    assert_eq!((evaluation.count, evaluation.total_bytes), (3, 300));
    assert_eq!(evaluation.items.len(), 1);
    assert_eq!(
        evaluation.items[0].id, ids[1],
        "the page starts at its offset"
    );
    assert_eq!(evaluation.items[0].on_disk, Some(100));

    // Total size: 5 x 1 MiB against a limit of 2 MiB keeps the two newest.
    let big = Station::new();
    let big_ids: Vec<String> = [5_u32, 4, 3, 2, 1]
        .iter()
        .enumerate()
        .map(|(i, age)| big.put(product(&format!("b{i}.png"), *age + 1, 1 << 20)))
        .collect();
    big.set(
        "size",
        policy(RetentionArea::All, RetentionCriterion::MaxTotalMib(2)),
    );
    assert_eq!(preview_ids(&big.retention(), "size"), big_ids[..3]);
    big.set(
        "size",
        policy(RetentionArea::All, RetentionCriterion::MaxTotalMib(5)),
    );
    assert!(preview_ids(&big.retention(), "size").is_empty());
}

#[test]
fn selectors_by_satellite_product_type_and_area_narrow_the_target() {
    let station = Station::new();
    let goes = station.put(product("a.png", 30, 10));
    let other = station.put(File {
        satellite: Some("goes-18".to_owned()),
        path: "goes-18/2026/11/01/image/b.png".to_owned(),
        ..product("b.png", 30, 10)
    });
    let text = station.put(File {
        kind: "emwin-text".to_owned(),
        path: "goes-19/2026/11/01/emwin-text/c.txt".to_owned(),
        ..product("c.txt", 30, 10)
    });
    let derived = station.put(File {
        area: Area::Derived,
        path: "goes-19/d.png".to_owned(),
        ..product("d.png", 30, 10)
    });
    let retention = station.retention();
    let mut by_satellite = policy(RetentionArea::Products, RetentionCriterion::days(1));
    by_satellite.satellites = vec!["goes-18".to_owned()];
    station.set("p", by_satellite);
    assert_eq!(preview_ids(&retention, "p"), std::slice::from_ref(&other));
    let mut by_type = policy(RetentionArea::Products, RetentionCriterion::days(1));
    by_type.product_types = vec!["emwin-text".to_owned()];
    station.set("p", by_type);
    assert_eq!(preview_ids(&retention, "p"), std::slice::from_ref(&text));
    station.set(
        "p",
        policy(RetentionArea::Derived, RetentionCriterion::days(1)),
    );
    assert_eq!(preview_ids(&retention, "p"), std::slice::from_ref(&derived));
    station.set("p", policy(RetentionArea::All, RetentionCriterion::days(1)));
    let all: BTreeSet<String> = preview_ids(&retention, "p").into_iter().collect();
    assert_eq!(all, BTreeSet::from([goes, other, text, derived]));
}

/// Task 257: a policy names several satellites and several product types (empty means all): it
/// selects exactly the files of those sets, and a file of the same type for another satellite, or of
/// the same satellite in another type, is left alone.
#[test]
fn a_policy_over_two_satellites_and_two_types_selects_exactly_those_files() {
    let station = Station::new();
    let mut ids = BTreeMap::new();
    for (satellite, kind) in [
        ("goes-18", "emwin-text"),
        ("goes-18", "unhandled-dcs"),
        ("goes-18", "image-abi"),
        ("goes-19", "emwin-text"),
        ("goes-19", "unhandled-dcs"),
        ("goes-19", "image-abi"),
        ("goes-16", "emwin-text"),
        ("goes-16", "unhandled-dcs"),
    ] {
        let name = format!("{satellite}-{kind}");
        let id = station.put(File {
            satellite: Some(satellite.to_owned()),
            kind: kind.to_owned(),
            path: format!("{satellite}/2026/11/01/{kind}/{name}"),
            ..product(&name, 30, 10)
        });
        ids.insert(name, id);
    }
    let retention = station.retention();
    let mut by_sets = policy(RetentionArea::Products, RetentionCriterion::days(1));
    by_sets.satellites = vec!["goes-18".to_owned(), "goes-19".to_owned()];
    by_sets.product_types = vec!["emwin-text".to_owned(), "unhandled-dcs".to_owned()];
    station.set("p", by_sets.clone());
    let found: BTreeSet<String> = preview_ids(&retention, "p").into_iter().collect();
    let expected: BTreeSet<String> = [
        "goes-18-emwin-text",
        "goes-18-unhandled-dcs",
        "goes-19-emwin-text",
        "goes-19-unhandled-dcs",
    ]
    .iter()
    .map(|name| ids[*name].clone())
    .collect();
    assert_eq!(found, expected);
    // Only the types: every satellite, including the one the other policy did not name.
    by_sets.satellites.clear();
    station.set("p", by_sets);
    assert_eq!(preview_ids(&retention, "p").len(), 6);
    // Nothing named: everything of the area.
    station.set(
        "p",
        policy(RetentionArea::Products, RetentionCriterion::days(1)),
    );
    assert_eq!(preview_ids(&retention, "p").len(), 8);
}

fn index_status(station: &Station, id: &str, status: swr_storage::index::ReceptionStatus) {
    let entry = swr_storage::index::IndexEntry {
        id: id.to_owned(),
        satellite: Some("goes-19".to_owned()),
        channel: None,
        region: Some("FD".to_owned()),
        product_type: "image-abi".to_owned(),
        format: Some("png".to_owned()),
        status,
        media: swr_storage::index::Media::Image,
        product_time: SystemTime::now() - DAY * 30,
        time_from_reception: false,
        width: None,
        height: None,
        bit_depth: None,
        reception: None,
        indexed_at: SystemTime::now(),
        rule: None,
        title: None,
    };
    swr_storage::index::upsert_blocking(&station.database, &entry).unwrap();
}

/// Task 257: a policy can select by reception status (delete the incomplete images already
/// stored). A product still in progress is never selected, a file the index does not know has no
/// status and is not selected by one, and a policy without the selector is unchanged.
#[test]
fn a_status_policy_selects_incomplete_images_and_never_an_in_progress_product() {
    use swr_config::RetentionStatus;
    use swr_storage::index::ReceptionStatus;
    let station = Station::new();
    let complete = station.put(product("complete.png", 30, 10));
    let incomplete = station.put(product("incomplete.png", 30, 10));
    let live = station.put(product("live.png", 30, 10));
    let unknown_to_the_index = station.put(File {
        kind: "emwin-text".to_owned(),
        path: "goes-19/2026/11/01/emwin-text/t.txt".to_owned(),
        ..product("t.txt", 30, 10)
    });
    index_status(&station, &complete, ReceptionStatus::Complete);
    index_status(&station, &incomplete, ReceptionStatus::Incomplete);
    index_status(&station, &live, ReceptionStatus::InProgress);
    let retention = station.retention();

    let mut only_incomplete = policy(RetentionArea::Products, RetentionCriterion::days(1));
    only_incomplete.statuses = vec![RetentionStatus::Incomplete];
    station.set("p", only_incomplete);
    assert_eq!(
        preview_ids(&retention, "p"),
        std::slice::from_ref(&incomplete)
    );

    // Both statuses: still not the product in progress, nor the file without a status.
    let mut both = policy(RetentionArea::Products, RetentionCriterion::days(1));
    both.statuses = vec![RetentionStatus::Complete, RetentionStatus::Incomplete];
    station.set("p", both);
    let found: BTreeSet<String> = preview_ids(&retention, "p").into_iter().collect();
    assert_eq!(
        found,
        BTreeSet::from([complete.clone(), incomplete.clone()])
    );

    // Without a status the policy sees every file that is not protected, the text included.
    station.set(
        "p",
        policy(RetentionArea::Products, RetentionCriterion::days(1)),
    );
    let all: BTreeSet<String> = preview_ids(&retention, "p").into_iter().collect();
    assert_eq!(
        all,
        BTreeSet::from([complete, incomplete, unknown_to_the_index])
    );
    assert!(!all.contains(&live));
}

/// Task 257: a maximum age in minutes, hours or weeks cuts at its own time.
#[test]
fn the_age_units_cut_at_their_own_time() {
    use swr_config::{Period, PeriodUnit};
    let station = Station::new();
    let make = |name: &str, minutes_old: u64| {
        station.put(File {
            minutes_old: Some(minutes_old),
            ..product(name, 0, 10)
        })
    };
    let ten_minutes = make("a.png", 10);
    let three_hours = make("b.png", 180);
    let two_weeks = make("c.png", 14 * 24 * 60);
    let retention = station.retention();
    for (period, expected) in [
        (
            Period::new(5, PeriodUnit::Minutes),
            vec![&ten_minutes, &three_hours, &two_weeks],
        ),
        (
            Period::new(1, PeriodUnit::Hours),
            vec![&three_hours, &two_weeks],
        ),
        (Period::new(12, PeriodUnit::Hours), vec![&two_weeks]),
        (Period::new(1, PeriodUnit::Weeks), vec![&two_weeks]),
        (Period::new(3, PeriodUnit::Weeks), vec![]),
    ] {
        station.set(
            "p",
            policy(RetentionArea::Products, RetentionCriterion::MaxAge(period)),
        );
        let found: BTreeSet<String> = preview_ids(&retention, "p").into_iter().collect();
        let expected: BTreeSet<String> = expected.into_iter().cloned().collect();
        assert_eq!(found, expected, "{}", period.describe());
    }
}

/// Task 257: the types the form offers are the types in the store, with their counts and sizes;
/// a type the index knows as an image is marked.
#[test]
fn the_types_in_the_store_are_listed_with_counts_and_sizes() {
    use swr_storage::index::ReceptionStatus;
    let station = Station::new();
    let first = station.put(product("a.png", 3, 10));
    station.put(product("b.png", 3, 20));
    station.put(File {
        kind: "emwin-text".to_owned(),
        path: "goes-19/2026/11/01/emwin-text/t.txt".to_owned(),
        ..product("t.txt", 3, 5)
    });
    index_status(&station, &first, ReceptionStatus::Complete);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let types = runtime
        .block_on(retention::stored_types(&station.database))
        .unwrap();
    let summary: Vec<(String, u64, u64, bool)> = types
        .into_iter()
        .map(|t| (t.product_type, t.count, t.bytes, t.image))
        .collect();
    assert_eq!(
        summary,
        [
            ("emwin-text".to_owned(), 1, 5, false),
            ("image".to_owned(), 2, 30, true),
        ]
    );
}

// Task 249: a policy of the derived area can select the versions one rule of automatic enhanced
/// products made (the rule of their index row); the versions of another rule and those made by hand
/// are left alone.
#[test]
fn a_rule_selector_narrows_the_derived_versions_to_one_rule() {
    let station = Station::new();
    let derived = |name: &str| File {
        area: Area::Derived,
        path: format!("goes-19/{name}"),
        ..product(name, 30, 10)
    };
    let fc = station.put(derived("fc.png"));
    let ir = station.put(derived("ir.png"));
    let manual = station.put(derived("manual.png"));
    for (id, rule) in [
        (&fc, Some("fc")),
        (&ir, Some("ch13-enhanced")),
        (&manual, None),
    ] {
        let entry = swr_storage::index::IndexEntry {
            id: id.clone(),
            satellite: Some("goes-19".to_owned()),
            channel: None,
            region: Some("FD".to_owned()),
            product_type: "enhanced".to_owned(),
            format: Some("png".to_owned()),
            status: swr_storage::index::ReceptionStatus::Complete,
            media: swr_storage::index::Media::Image,
            product_time: SystemTime::now() - DAY * 30,
            time_from_reception: false,
            width: None,
            height: None,
            bit_depth: None,
            reception: None,
            indexed_at: SystemTime::now(),
            rule: rule.map(str::to_owned),
            title: None,
        };
        swr_storage::index::upsert_blocking(&station.database, &entry).unwrap();
    }
    let retention = station.retention();
    let mut by_rule = policy(RetentionArea::Derived, RetentionCriterion::days(1));
    by_rule.rule = Some("fc".to_owned());
    station.set("p", by_rule);
    assert_eq!(preview_ids(&retention, "p"), std::slice::from_ref(&fc));
    let digest = swr_storage::retention::policy_digest(
        "p",
        &policy(RetentionArea::Derived, RetentionCriterion::days(1)),
    );
    let mut with_rule = policy(RetentionArea::Derived, RetentionCriterion::days(1));
    with_rule.rule = Some("fc".to_owned());
    assert_ne!(
        swr_storage::retention::policy_digest("p", &with_rule),
        digest
    );
    station.set(
        "p",
        policy(RetentionArea::Derived, RetentionCriterion::days(1)),
    );
    let all: BTreeSet<String> = preview_ids(&retention, "p").into_iter().collect();
    assert_eq!(all, BTreeSet::from([fc, ir, manual]));
}

// Task 431: the default policies of the USRG composites delete the composites older than their
// age, in both families of rules, and keep a plain false-colour product of the same age and a
// composite younger than the age.
#[test]
fn the_default_composite_policies_delete_only_old_composites() {
    let station = Station::new();
    let derived = |name: &str, age_days: u32| File {
        area: Area::Derived,
        path: format!("goes-19/{name}"),
        ..product(name, age_days, 10)
    };
    let entry = |id: &String, rule: &str, age_days: u32| swr_storage::index::IndexEntry {
        id: id.clone(),
        satellite: Some("goes-19".to_owned()),
        channel: None,
        region: Some("FD".to_owned()),
        product_type: "enhanced".to_owned(),
        format: Some("png".to_owned()),
        status: swr_storage::index::ReceptionStatus::Complete,
        media: swr_storage::index::Media::Image,
        product_time: SystemTime::now() - DAY * age_days,
        time_from_reception: false,
        width: None,
        height: None,
        bit_depth: None,
        reception: None,
        indexed_at: SystemTime::now(),
        rule: Some(rule.to_owned()),
        title: None,
    };
    let old_color = station.put(derived("old-geocolor.png", 5));
    let old_fusion = station.put(derived("old-geofusion.png", 5));
    let old_himawari = station.put(derived("old-geocolor-h9.png", 5));
    let young_color = station.put(derived("young-geocolor.png", 1));
    let old_plain = station.put(derived("old-fc.png", 5));
    for (id, rule, age) in [
        (&old_color, "usrg-geocolor", 5),
        (&old_fusion, "usrg-geofusion", 5),
        (&old_himawari, "usrg-geocolor-himawari9", 5),
        (&young_color, "usrg-geocolor", 1),
        (&old_plain, "fc-usradioguy", 5),
    ] {
        swr_storage::index::upsert_blocking(&station.database, &entry(id, rule, age)).unwrap();
    }
    let defaults = swr_config::default_composite_policies();
    assert_eq!(defaults.len(), 4);
    for (id, policy) in defaults {
        station.set(&id, policy);
    }
    let retention = station.retention();
    let mut gone = BTreeSet::new();
    for id in [
        "composite-usrg-geocolor",
        "composite-usrg-geofusion",
        "composite-usrg-geocolor-himawari9",
        "composite-usrg-geofusion-himawari9",
    ] {
        let before = station.references();
        assert_eq!(run(&retention, id).outcome, Some(Outcome::Completed));
        gone.extend(before.difference(&station.references()).cloned());
    }
    assert_eq!(gone, BTreeSet::from([old_color, old_fusion, old_himawari]));
    assert!(station.references().contains(&young_color));
    assert!(station.references().contains(&old_plain));
}

#[test]
fn the_preview_changes_nothing_and_equals_what_the_run_removes() {
    let station = Station::new();
    for i in 0..120_u32 {
        station.put(product(&format!("f{i:03}.png"), 200 - i, 7));
    }
    station.set(
        "count",
        policy(RetentionArea::Products, RetentionCriterion::MaxFiles(10)),
    );
    let retention = station.retention();
    let disk = station.disk();
    let references = station.references();
    let previewed = preview_ids(&retention, "count");
    assert_eq!(previewed.len(), 110);
    // Twice: the preview is read-only.
    assert_eq!(preview_ids(&retention, "count"), previewed);
    assert_eq!(station.disk(), disk);
    assert_eq!(station.references(), references);

    let removed = station.removed.subscribe(1024);
    let record = run(&retention, "count");
    assert_eq!(record.outcome, Some(Outcome::Completed));
    assert_eq!(
        (record.files_removed, record.bytes_released, record.errors),
        (110, 770, 0)
    );
    let gone: BTreeSet<String> = references
        .difference(&station.references())
        .cloned()
        .collect();
    assert_eq!(gone, previewed.iter().cloned().collect());
    let mut notified = Vec::new();
    while let Some(delivery) = removed.try_recv() {
        notified.push(delivery.event.id);
    }
    assert_eq!(
        notified, previewed,
        "one product removed event per file, in order"
    );
    // Each removal is in the history with its size, and the run with its totals.
    let runs = retention::runs_blocking(&station.database, 10).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].criterion, "maxFiles=10");
    let removals = retention::removals_blocking(&station.database, &runs[0].id, 1000).unwrap();
    assert_eq!(removals.len(), 110);
    assert!(
        removals
            .iter()
            .all(|r| r.outcome == "removed" && r.size == 7)
    );
    // Nothing is selected any more.
    assert!(preview_ids(&retention, "count").is_empty());
    assert_eq!(station.references().len(), 10);
}

#[test]
fn protected_files_are_never_candidates() {
    let station = Station::new();
    let old = station.put(product("old.png", 30, 10));
    // Stored a moment ago: it may still be completed.
    let fresh = station.put(File {
        stored_at: Some(SystemTime::now()),
        ..product("fresh.png", 30, 10)
    });
    // A product of the reception in progress.
    receptions::open_blocking(
        &station.database,
        &NewReception {
            id: "r-live".to_owned(),
            instance: "main".to_owned(),
            started: SystemTime::now(),
            satellite: None,
            satellite_version: None,
            plugin: "goes-hrit".to_owned(),
            plugin_version: None,
            pipeline: "p".to_owned(),
            pipeline_version: None,
            source_kind: SourceKind::Device,
            source_id: "rtlsdr:sn:1".to_owned(),
            source_model: None,
            source_serial: None,
            frequency_hz: None,
            sample_rate_hz: None,
            pass: None,
        },
    )
    .unwrap();
    let live = station.put(File {
        reception: Some("r-live".to_owned()),
        ..product("live.png", 30, 10)
    });
    // A reference whose path would leave the area.
    let outside = station.root.join("outside.txt");
    fs::write(&outside, b"keep").unwrap();
    let hostile = station.reference(&File {
        path: "../outside.txt".to_owned(),
        ..product("x", 30, 10)
    });
    station.set(
        "age",
        policy(RetentionArea::All, RetentionCriterion::days(1)),
    );
    let retention = station.retention();
    assert_eq!(preview_ids(&retention, "age"), std::slice::from_ref(&old));
    let record = run(&retention, "age");
    assert_eq!(record.files_removed, 1);
    let left = station.references();
    for id in [&fresh, &live, &hostile] {
        assert!(left.contains(id));
    }
    assert!(!left.contains(&old));
    assert!(outside.exists());
}

#[test]
fn dependants_and_cache_files_go_with_their_original_and_the_index_is_told() {
    let station = Station::new();
    let original = station.put(product("full-disk.png", 30, 100));
    let derived = station.put(File {
        area: Area::Derived,
        path: "goes-19/full-disk-enhanced.png".to_owned(),
        parent: Some(original.clone()),
        ..product("e", 30, 40)
    });
    let cache = station.directory(Area::Cache);
    let thumbnail = swr_storage::cache::thumbnail_path(&cache, &original, 256).unwrap();
    fs::create_dir_all(thumbnail.parent().unwrap()).unwrap();
    fs::write(&thumbnail, b"t").unwrap();
    let preview = swr_storage::cache::preview_path(&cache, &original, 2048, 85).unwrap();
    fs::create_dir_all(preview.parent().unwrap()).unwrap();
    fs::write(&preview, b"p").unwrap();
    let keep = station.put(product("recent.png", 1, 5));

    station.set(
        "age",
        policy(RetentionArea::Products, RetentionCriterion::days(7)),
    );
    let retention = station.retention();
    let (_, evaluation) = retention.preview_blocking("age", 0, 10).unwrap();
    assert_eq!(evaluation.items.len(), 1);
    assert_eq!(evaluation.items[0].dependants, 1);
    let removed = station.removed.subscribe(16);
    let record = run(&retention, "age");
    assert_eq!((record.files_removed, record.bytes_released), (2, 140));
    assert_eq!(
        station.references(),
        BTreeSet::from([keep]),
        "no orphan reference"
    );
    let products = station
        .directory(Area::Products)
        .join("goes-19/2026/11/01/image");
    assert!(!products.join("full-disk.png").exists());
    assert!(!products.join("full-disk.png.record").exists());
    assert!(
        !station
            .directory(Area::Derived)
            .join("goes-19/full-disk-enhanced.png")
            .exists()
    );
    assert!(!thumbnail.exists() && !preview.exists());
    let ids: Vec<String> = std::iter::from_fn(|| removed.try_recv().map(|d| d.event.id)).collect();
    assert_eq!(ids, [derived.clone(), original.clone()]);
    let removals = retention::removals_blocking(&station.database, &record.id, 10).unwrap();
    assert_eq!(removals[0].dependant_of.as_deref(), Some(original.as_str()));
}

#[test]
fn a_failed_removal_keeps_its_reference_and_is_recorded() {
    let station = Station::new();
    let first = station.put(product("a.png", 30, 10));
    // Where the file should be there is a directory: it cannot be removed as a file.
    let blocked = File {
        path: "goes-19/2026/11/01/image/blocked.png".to_owned(),
        ..product("blocked.png", 29, 10)
    };
    fs::create_dir_all(station.directory(Area::Products).join(&blocked.path)).unwrap();
    let blocked_id = station.reference(&blocked);
    let last = station.put(product("c.png", 28, 10));
    let events = station.events.subscribe(64);
    // Keep one file: the failure counts as handled, so the newest is not removed instead.
    station.set(
        "count",
        policy(RetentionArea::Products, RetentionCriterion::MaxFiles(1)),
    );
    let retention = station.retention();
    let record = run(&retention, "count");
    assert_eq!(record.outcome, Some(Outcome::Completed));
    assert_eq!((record.files_removed, record.errors), (1, 1));
    let left = station.references();
    assert!(!left.contains(&first));
    assert!(left.contains(&blocked_id) && left.contains(&last));
    let removals = retention::removals_blocking(&station.database, &record.id, 10).unwrap();
    assert!(removals.iter().any(|r| r.file_id == blocked_id
        && r.outcome == "failed"
        && r.error.as_deref() == Some("not_a_file")));
    let failures = std::iter::from_fn(|| events.try_recv())
        .filter(|d| matches!(d.event, RetentionEvent::RemovalFailed { .. }))
        .count();
    assert_eq!(failures, 1);
}

#[test]
fn an_interrupted_run_is_closed_at_start_and_the_next_run_finishes_safely() {
    let station = Station::new();
    let gone = station.put(product("gone.png", 30, 10));
    let other = station.put(product("other.png", 30, 10));
    station.set(
        "age",
        policy(RetentionArea::Products, RetentionCriterion::days(1)),
    );
    // The process ends during a run: the run record is written, the thread dies before its first
    // batch is recorded (a panic stands for the crash) ...
    let crashing = Retention::new(
        station.database.clone(),
        station.options(Arc::new(|| panic!("the process ends here"))),
    );
    let crashed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        crashing.run_now_blocking("age", Trigger::Scheduled, &StopToken::new())
    }));
    assert!(crashed.is_err());
    let open = retention::runs_blocking(&station.database, 10).unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].outcome, None, "the run record is left open");
    // ... after one file was removed and before its reference was.
    let path = station
        .directory(Area::Products)
        .join("goes-19/2026/11/01/image/gone.png");
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(&path, permissions).unwrap();
    fs::remove_file(&path).unwrap();
    let (_, evaluation) = station.retention().preview_blocking("age", 0, 10).unwrap();
    let missing = evaluation.items.iter().find(|c| c.id == gone).unwrap();
    assert_eq!(
        missing.on_disk, None,
        "a missing file is shown as unavailable"
    );
    assert_eq!(
        missing.size, 10,
        "the size from the reference is still real"
    );

    // The next start closes the run as interrupted, and the next run finishes the work.
    let events = station.events.subscribe(64);
    let started = Retention::start(
        station.database.clone(),
        station.options(Arc::new(|| false)),
        &station.threads,
    )
    .unwrap();
    assert!(
        std::iter::from_fn(|| events.try_recv())
            .any(|d| d.event == RetentionEvent::Recovered { runs: 1 })
    );
    let history = retention::runs_blocking(&station.database, 10).unwrap();
    assert_eq!(history[0].outcome, Some(Outcome::Interrupted));
    let record = run(&started, "age");
    assert_eq!((record.files_removed, record.errors), (2, 0));
    let left = station.references();
    assert!(!left.contains(&gone) && !left.contains(&other));
    assert!(started.shutdown(Duration::from_secs(5)));
}

#[test]
fn a_stopped_run_removes_nothing_more_and_is_recorded() {
    let station = Station::new();
    station.put(product("a.png", 30, 10));
    station.set(
        "age",
        policy(RetentionArea::Products, RetentionCriterion::days(1)),
    );
    let events = station.events.subscribe(8);
    let stopper = StopToken::new();
    stopper.stop();
    let record = station
        .retention()
        .run_now_blocking("age", Trigger::Manual, &stopper)
        .unwrap();
    assert_eq!(record.outcome, Some(Outcome::Stopped));
    assert_eq!(record.files_removed, 0);
    assert_eq!(station.references().len(), 1);
    assert!(
        std::iter::from_fn(|| events.try_recv())
            .any(|d| matches!(d.event, RetentionEvent::RunFinished { .. }))
    );
}

#[test]
fn disabling_a_policy_stops_the_run_at_the_batch_boundary_and_a_disabled_policy_never_runs() {
    let station = Station::new();
    for i in 0..(retention::BATCH * 3) {
        station.put(product(&format!("f{i:03}.png"), 100, 1));
    }
    station.set(
        "age",
        policy(RetentionArea::Products, RetentionCriterion::days(1)),
    );
    let policies = Arc::clone(&station.policies);
    let calls = Arc::new(Mutex::new(0_u32));
    let counter = Arc::clone(&calls);
    // The busy check runs before each batch: disable the policy before the second one.
    let retention = Retention::new(
        station.database.clone(),
        station.options(Arc::new(move || {
            let mut calls = counter.lock().unwrap();
            *calls += 1;
            if *calls == 2 {
                policies
                    .lock()
                    .unwrap()
                    .policies
                    .get_mut("age")
                    .unwrap()
                    .enabled = false;
            }
            false
        })),
    );
    let record = retention
        .run_now_blocking("age", Trigger::Manual, &StopToken::new())
        .unwrap();
    assert_eq!(record.outcome, Some(Outcome::Stopped));
    assert_eq!(record.files_removed, u64::from(retention::BATCH));
    let before = station.references();
    assert!(matches!(
        retention.run_now_blocking("age", Trigger::Manual, &StopToken::new()),
        Err(retention::RetentionError::PolicyDisabled)
    ));
    assert_eq!(station.references(), before);
    // A request with an outdated preview or for a disabled policy is refused.
    let (digest, _) = retention.preview_blocking("age", 0, 1).unwrap();
    assert!(matches!(
        retention.check_digest("age", "0000"),
        Err(retention::RetentionError::PreviewOutdated)
    ));
    assert!(retention.check_digest("age", &digest).is_ok());
}

#[test]
fn the_retention_history_is_part_of_the_logical_export() {
    let station = Station::new();
    station.put(product("a.png", 30, 10));
    station.set(
        "age",
        policy(RetentionArea::Products, RetentionCriterion::days(1)),
    );
    run(&station.retention(), "age");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let target = station.root.join("export.jsonl");
    runtime
        .block_on(
            station
                .database
                .snapshot(swr_storage::db::SnapshotForm::Logical, target.clone()),
        )
        .unwrap();
    let text = fs::read_to_string(target).unwrap();
    assert!(text.contains("\"retention_runs\""));
    assert!(text.contains("\"retention_removals\""));
    let page = runtime
        .block_on(retention::runs(&station.database, 10, 0))
        .unwrap();
    assert_eq!(page.total, 1);
}
