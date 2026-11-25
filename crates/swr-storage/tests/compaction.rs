// SPDX-License-Identifier: GPL-3.0-or-later

//! Lossless compaction (task 223) in the storage retention, with a stand-in compactor (the real
//! one, with real images, is exercised by `crates/swr-image/tests/compaction.rs`; the steps of a
//! compaction cut by a stop are settled in the unit tests of `src/compaction.rs`): what is eligible
//! and what is not, the preview that equals the run and changes nothing, a new file that is not
//! smaller or does not verify (the original is kept and the case is counted), a damaged original,
//! the audit (run, journal, history, reference columns, index format) and the settlement at the
//! start of the retention.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use swr_config::{RetentionAction, RetentionArea, RetentionCriterion, RetentionPolicy};
use swr_core::{EventBus, StandardState, StopToken, ThreadManager};
use swr_storage::Area;
use swr_storage::ProductRemoved;
use swr_storage::compaction::{self, BACKUP_SUFFIX, JournalEntry, NEW_SUFFIX, State};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::files::{self, FileReference};
use swr_storage::history;
use swr_storage::index::{self, IndexEntry, Media, ReceptionStatus};
use swr_storage::receptions::{self, NewReception, SourceKind};
use swr_storage::retention::{
    self, CompactRefusal, Compacted, Compactor, Outcome, PolicySet, Retention, RetentionEvent,
    RetentionOptions, Trigger,
};

const DAY: Duration = Duration::from_hours(24);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// The new file is half the size and verifies.
    Halve,
    /// The new file is as large as the original (not worth keeping).
    Same,
    /// The new file is written but does not decode to the same pixels when it is read back.
    Corrupt,
    /// The compactor itself found the new file different (before anything is written).
    CorruptAtOnce,
    /// The compactor does not take the image.
    Refuse,
    /// The process ends while the new file is verified (a panic stands for it).
    Crash,
}

/// A compactor that needs no image: the "pixels" of a file are its checksum before compacting.
struct Fake {
    mode: Mode,
    pixels: Mutex<HashMap<String, String>>,
    calls: AtomicU32,
}

impl Compactor for Fake {
    fn compact(&self, original: Vec<u8>) -> Result<Compacted, CompactRefusal> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let pixels = files::checksum_of(&original);
        let bytes = match self.mode {
            Mode::Refuse => return Err(CompactRefusal::Unsupported("unsupported_image")),
            Mode::CorruptAtOnce => return Err(CompactRefusal::VerifyFailed),
            Mode::Same => original.clone(),
            Mode::Halve | Mode::Corrupt | Mode::Crash => {
                let mut half = b"WEBP".to_vec();
                half.extend_from_slice(&original[..original.len() / 2 - 4]);
                half
            }
        };
        self.pixels
            .lock()
            .unwrap()
            .insert(files::checksum_of(&bytes), pixels.clone());
        Ok(Compacted {
            bytes,
            pixel_checksum: pixels,
            depth: 8,
            format: "webp",
        })
    }

    fn pixel_checksum(&self, stored: Vec<u8>, _depth: u8) -> Result<String, CompactRefusal> {
        match self.mode {
            Mode::Corrupt => return Ok("not the same pixels".to_owned()),
            Mode::Crash => panic!("the process ends here"),
            _ => {}
        }
        let key = files::checksum_of(&stored);
        Ok(self
            .pixels
            .lock()
            .unwrap()
            .get(&key)
            .cloned()
            .unwrap_or(key))
    }
}

struct Station {
    _dir: tempfile::TempDir,
    root: PathBuf,
    database: Database,
    threads: ThreadManager,
    policies: Arc<Mutex<PolicySet>>,
    events: EventBus<RetentionEvent>,
}

struct Image {
    name: String,
    age_days: u32,
    size: usize,
    depth: Option<u32>,
    format: &'static str,
    status: ReceptionStatus,
    media: Media,
    stored_at: Option<SystemTime>,
    reception: Option<String>,
    parent: Option<String>,
}

fn image(name: &str, age_days: u32, size: usize) -> Image {
    Image {
        name: name.to_owned(),
        age_days,
        size,
        depth: Some(8),
        format: "png",
        status: ReceptionStatus::Complete,
        media: Media::Image,
        stored_at: None,
        reception: None,
        parent: None,
    }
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
            events: EventBus::new(),
        }
    }

    fn products(&self) -> PathBuf {
        self.root.join("products")
    }

    #[allow(clippy::unused_self)]
    fn fake(&self, mode: Mode) -> Arc<Fake> {
        Arc::new(Fake {
            mode,
            pixels: Mutex::new(HashMap::new()),
            calls: AtomicU32::new(0),
        })
    }

    fn retention_with(&self, compactor: Option<Arc<dyn Compactor>>) -> Retention {
        Retention::new(self.database.clone(), self.options(compactor))
    }

    fn options(&self, compactor: Option<Arc<dyn Compactor>>) -> RetentionOptions {
        let root = self.root.clone();
        let policies = Arc::clone(&self.policies);
        RetentionOptions {
            directories: Arc::new(move |area: Area| root.join(area.name())),
            policies: Arc::new(move || policies.lock().unwrap().clone()),
            busy: Arc::new(|| false),
            removed: EventBus::<ProductRemoved>::new(),
            events: self.events.clone(),
            compactor,
        }
    }

    fn set(&self, id: &str, policy: RetentionPolicy) {
        self.policies
            .lock()
            .unwrap()
            .policies
            .insert(id.to_owned(), policy);
    }

    /// A stored image: its content on disk (read-only, with its record), its reference and its
    /// index row.
    fn put(&self, image: &Image) -> String {
        let relative = format!("goes-19/2026/11/01/image-abi/{}", image.name);
        let path = self.products().join(&relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let bytes: Vec<u8> = (0..image.size)
            .map(|i| u8::try_from((i * 7 + image.name.len()) % 251).unwrap())
            .collect();
        fs::write(&path, &bytes).unwrap();
        fs::write(format!("{}.record", path.display()), b"record").unwrap();
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions).unwrap();
        let now = SystemTime::now();
        let time = now - DAY * image.age_days;
        let reference = FileReference {
            area: Area::Products,
            path: relative,
            size: image.size as u64,
            checksum: files::checksum_of(&bytes),
            layout_version: 1,
            satellite: Some("goes-19".to_owned()),
            plugin: "goes-hrit".to_owned(),
            product_type: "image-abi".to_owned(),
            product_time: time,
            time_from_reception: false,
            stored_at: image.stored_at.unwrap_or(now - DAY),
            reception: image.reception.clone(),
            parent_id: image.parent.clone(),
        };
        assert!(files::record_blocking(&self.database, &reference).unwrap());
        let id = reference.id();
        index::upsert_blocking(
            &self.database,
            &IndexEntry {
                id: id.clone(),
                satellite: Some("goes-19".to_owned()),
                channel: Some("13".to_owned()),
                region: Some("FD".to_owned()),
                product_type: "image-abi".to_owned(),
                format: Some(image.format.to_owned()),
                status: image.status,
                media: image.media,
                product_time: time,
                time_from_reception: false,
                width: Some(10),
                height: Some(10),
                bit_depth: image.depth,
                reception: image.reception.clone(),
                indexed_at: now,
                rule: None,
                title: None,
            },
        )
        .unwrap();
        id
    }

    fn path_of(&self, image: &Image) -> PathBuf {
        self.products()
            .join(format!("goes-19/2026/11/01/image-abi/{}", image.name))
    }

    /// Every file under the products directory, with its checksum (hidden ones included).
    fn disk(&self) -> BTreeMap<PathBuf, String> {
        fn walk(dir: &Path, out: &mut BTreeMap<PathBuf, String>) {
            let Ok(entries) = fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else {
                    out.insert(path.clone(), files::checksum_of_file(&path).unwrap());
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(&self.products(), &mut out);
        out
    }

    fn references(&self) -> BTreeSet<String> {
        index::references_after_blocking(&self.database, "", 1000)
            .unwrap()
            .into_iter()
            .map(|(id, _, _)| id)
            .collect()
    }

    fn state(&self, id: &str) -> State {
        compaction::state_blocking(&self.database, id)
            .unwrap()
            .unwrap()
    }

    /// Everything the database holds about the files: the state of each reference, the history of
    /// each product, the runs and the journals.
    fn rows(&self) -> (Vec<State>, usize, usize, usize) {
        let ids = self.references();
        let states: Vec<State> = ids.iter().map(|id| self.state(id)).collect();
        let history: usize = ids
            .iter()
            .map(|id| {
                history::list_blocking(&self.database, id, 200)
                    .unwrap()
                    .len()
            })
            .sum();
        let runs = retention::runs_blocking(&self.database, 200).unwrap();
        let journal: usize = runs
            .iter()
            .map(|r| {
                compaction::journal_blocking(&self.database, &r.id)
                    .unwrap()
                    .len()
            })
            .sum();
        (states, history, runs.len(), journal)
    }

    /// The journal of the newest run.
    fn journal(&self) -> Vec<JournalEntry> {
        let runs = retention::runs_blocking(&self.database, 1).unwrap();
        compaction::journal_blocking(&self.database, &runs[0].id).unwrap()
    }
}

impl Drop for Station {
    fn drop(&mut self) {
        let _ = self.database.shutdown(Duration::from_secs(5));
    }
}

fn compaction_policy(days: u64) -> RetentionPolicy {
    RetentionPolicy {
        name: "compact".to_owned(),
        enabled: true,
        action: RetentionAction::CompactLossless,
        area: RetentionArea::Products,
        satellites: Vec::new(),
        product_types: Vec::new(),
        statuses: Vec::new(),
        rule: None,
        criterion: RetentionCriterion::days(days),
        schedule: None,
    }
}

fn preview_ids(retention: &Retention) -> Vec<String> {
    let (_, evaluation) = retention.preview_blocking("c", 0, 200).unwrap();
    evaluation.items.into_iter().map(|c| c.id).collect()
}

fn run(retention: &Retention) -> retention::RunRecord {
    retention
        .run_now_blocking("c", Trigger::Manual, &StopToken::new())
        .unwrap()
}

#[test]
fn only_an_eligible_image_old_enough_and_not_protected_is_selected() {
    let station = Station::new();
    let eligible = station.put(&image("ok.png", 40, 4000));
    let eligible_4 = station.put(&Image {
        depth: Some(4),
        ..image("four-bits.png", 41, 4000)
    });
    // Everything below is left alone, each for its reason.
    station.put(&image("recent.png", 5, 4000));
    station.put(&Image {
        depth: Some(16),
        ..image("sixteen.png", 40, 4000)
    });
    station.put(&Image {
        depth: None,
        ..image("unknown-depth.png", 40, 4000)
    });
    station.put(&Image {
        format: "txt",
        media: Media::Other,
        ..image("note.txt", 40, 4000)
    });
    station.put(&Image {
        format: "webp",
        ..image("already-webp.png", 40, 4000)
    });
    station.put(&Image {
        status: ReceptionStatus::InProgress,
        ..image("in-flight.png", 40, 4000)
    });
    station.put(&Image {
        stored_at: Some(SystemTime::now()),
        ..image("just-stored.png", 40, 4000)
    });
    let parent = station.put(&image("parent.png", 3, 100));
    station.put(&Image {
        parent: Some(parent),
        ..image("derived-version.png", 40, 4000)
    });
    receptions::open_blocking(
        &station.database,
        &NewReception {
            id: "live".to_owned(),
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
    station.put(&Image {
        reception: Some("live".to_owned()),
        ..image("live.png", 40, 4000)
    });
    station.set("c", compaction_policy(30));
    let retention = station.retention_with(Some(station.fake(Mode::Halve)));
    // Oldest first.
    assert_eq!(
        preview_ids(&retention),
        [eligible_4.clone(), eligible.clone()]
    );

    // After the run, what was compacted is not selected again.
    let record = run(&retention);
    assert_eq!(record.outcome, Some(Outcome::Completed));
    assert_eq!(record.files_removed, 2);
    assert!(preview_ids(&retention).is_empty());
    assert_eq!(station.state(&eligible).format.as_deref(), Some("webp"));
    // The same files are selected by a policy of another action only by its own rules.
    let mut delete = compaction_policy(30);
    delete.action = RetentionAction::Delete;
    station.set("c", delete);
    assert!(!preview_ids(&retention).is_empty());
}

#[test]
fn the_preview_writes_nothing_and_equals_what_the_run_compacts() {
    let station = Station::new();
    let images: Vec<Image> = (0..7)
        .map(|i| image(&format!("f{i}.png"), 100 - i, 2000 + 100 * i as usize))
        .collect();
    let ids: Vec<String> = images.iter().map(|i| station.put(i)).collect();
    station.set("c", compaction_policy(10));
    let fake = station.fake(Mode::Halve);
    let retention = station.retention_with(Some(fake.clone()));
    let disk = station.disk();
    let rows = station.rows();

    let (digest, evaluation) = retention.preview_blocking("c", 0, 200).unwrap();
    assert_eq!(digest.len(), 32);
    assert_eq!(evaluation.count, 7);
    assert_eq!(
        evaluation.total_bytes,
        (0..7).map(|i| 2000 + 100 * i).sum::<u64>()
    );
    // The estimate really encodes five of them, in memory, and says how many.
    let estimate = evaluation.estimate.clone().unwrap();
    assert_eq!(estimate.samples, 5);
    assert!(estimate.sample_bytes_after < estimate.sample_bytes_before);
    assert!(estimate.saving_bytes > 0 && estimate.saving_bytes < evaluation.total_bytes);
    assert_eq!(fake.calls.load(Ordering::Relaxed), 5);
    // Only the first page of a preview pays for it.
    let (_, second) = retention.preview_blocking("c", 3, 3).unwrap();
    assert_eq!(second.estimate, None);
    // Nothing changed: files, bytes, rows.
    assert_eq!(station.disk(), disk);
    assert_eq!(station.rows(), rows);
    assert_eq!(
        evaluation
            .items
            .iter()
            .map(|c| c.id.clone())
            .collect::<Vec<_>>(),
        ids,
        "oldest first"
    );

    // The run compacts exactly the previewed files.
    let record = run(&retention);
    assert_eq!(record.outcome, Some(Outcome::Completed));
    assert_eq!(
        (record.files_removed, record.files_skipped, record.errors),
        (7, 0, 0)
    );
    let saved: u64 = images
        .iter()
        .map(|i| (i.size as u64) - ((i.size as u64) / 2))
        .sum();
    assert_eq!(record.bytes_released, saved);
    assert_eq!(station.references().len(), 7, "every reference is kept");
    for id in &ids {
        assert_eq!(station.state(id).format.as_deref(), Some("webp"));
    }
}

#[test]
fn a_compacted_file_is_replaced_in_one_step_and_audited() {
    let station = Station::new();
    let one = image("a.png", 40, 3000);
    let id = station.put(&one);
    let original = fs::read(station.path_of(&one)).unwrap();
    station.set("c", compaction_policy(30));
    let events = station.events.subscribe(64);
    let retention = station.retention_with(Some(station.fake(Mode::Halve)));
    let record = run(&retention);
    assert_eq!(record.outcome, Some(Outcome::Completed));
    assert_eq!((record.files_removed, record.bytes_released), (1, 1500));

    // The file in place is the new one, read-only, under the same name; nothing is left beside it
    // but its record.
    let path = station.path_of(&one);
    let now = fs::read(&path).unwrap();
    assert_eq!(now.len(), 1500);
    assert!(now.starts_with(b"WEBP"));
    assert!(fs::metadata(&path).unwrap().permissions().readonly());
    let mut names: Vec<String> = fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["a.png", "a.png.record"]);

    // The reference: new size and checksum, the received checksum kept, the pixel checksum, the
    // time; the index says webp.
    let state = station.state(&id);
    assert_eq!(state.size, 1500);
    assert_eq!(state.checksum, files::checksum_of(&now));
    assert_eq!(state.received_checksum, Some(files::checksum_of(&original)));
    assert_eq!(state.pixel_checksum, Some(files::checksum_of(&original)));
    assert!(state.compacted_at.is_some());
    assert_eq!(state.format.as_deref(), Some("webp"));
    assert_eq!(state.skipped, None);
    // The product history has the entry with the sizes before and after.
    let entries = history::list_blocking(&station.database, &id, 10).unwrap();
    let compacted: Vec<_> = entries.iter().filter(|e| e.kind == "compacted").collect();
    assert_eq!(compacted.len(), 1);
    let detail: serde_json::Value = serde_json::from_str(&compacted[0].detail).unwrap();
    assert_eq!(detail["bytesBefore"], 3000);
    assert_eq!(detail["bytesAfter"], 1500);
    assert_eq!(detail["policy"], "c");
    assert_eq!(detail["action"], "compactLossless");
    // The journal closed, and the run and the log events say the same.
    let journal = station.journal();
    assert_eq!(journal.len(), 1);
    assert_eq!(
        (journal[0].outcome.as_str(), journal[0].size_after),
        ("compacted", Some(1500))
    );
    let runs = retention::runs_blocking(&station.database, 5).unwrap();
    assert_eq!(
        (runs[0].action.as_str(), runs[0].files_removed),
        ("compactLossless", 1)
    );
    let found: Vec<RetentionEvent> = std::iter::from_fn(|| events.try_recv())
        .map(|d| d.event)
        .collect();
    assert!(found.iter().any(|e| matches!(
        e,
        RetentionEvent::Compacted {
            before: 3000,
            after: 1500,
            ..
        }
    )));
}

/// A compactor that gives a file of a fixed size, to find the exact edge of "at least 2 % smaller".
struct Exactly(usize);

impl Compactor for Exactly {
    fn compact(&self, _original: Vec<u8>) -> Result<Compacted, CompactRefusal> {
        Ok(Compacted {
            bytes: vec![b'w'; self.0],
            pixel_checksum: "same".to_owned(),
            depth: 8,
            format: "webp",
        })
    }

    fn pixel_checksum(&self, _: Vec<u8>, _: u8) -> Result<String, CompactRefusal> {
        Ok("same".to_owned())
    }
}

#[test]
fn a_file_that_does_not_get_smaller_is_kept_marked_and_not_tried_again() {
    let station = Station::new();
    let one = image("flat.png", 40, 3000);
    let id = station.put(&one);
    let before = station.disk();
    station.set("c", compaction_policy(30));
    let fake = station.fake(Mode::Same);
    let retention = station.retention_with(Some(fake.clone()));
    let record = run(&retention);
    assert_eq!(record.outcome, Some(Outcome::Completed));
    assert_eq!(
        (record.files_removed, record.files_skipped, record.errors),
        (0, 1, 0)
    );
    assert_eq!(station.disk(), before, "the original is untouched");
    let state = station.state(&id);
    assert_eq!(state.skipped.as_deref(), Some("not_smaller"));
    assert_eq!(state.compacted_at, None);
    assert_eq!(state.format.as_deref(), Some("png"));
    let journal = station.journal();
    assert_eq!(
        (journal[0].outcome.as_str(), journal[0].detail.as_deref()),
        ("skipped", Some("not_smaller"))
    );
    // Not selected again, not encoded again.
    assert!(preview_ids(&retention).is_empty());
    let again = run(&retention);
    assert_eq!((again.files_removed, again.files_skipped), (0, 0));
    assert_eq!(fake.calls.load(Ordering::Relaxed), 1);

    // The edge is exact: 981 of 1000 octets is 1.9 % smaller (kept as received), 980 is 2 %.
    for (size, compacted) in [(981, false), (980, true)] {
        let edge = Station::new();
        let tight = image("tight.png", 40, 1000);
        let id = edge.put(&tight);
        edge.set("c", compaction_policy(30));
        let original = fs::read(edge.path_of(&tight)).unwrap();
        let retention = edge.retention_with(Some(Arc::new(Exactly(size))));
        let record = run(&retention);
        if compacted {
            assert_eq!(
                (record.files_removed, record.files_skipped),
                (1, 0),
                "{size}"
            );
            assert_eq!(edge.state(&id).size, 980);
        } else {
            assert_eq!(
                (record.files_removed, record.files_skipped),
                (0, 1),
                "{size}"
            );
            assert_eq!(fs::read(edge.path_of(&tight)).unwrap(), original);
        }
    }
}

#[test]
fn a_new_file_that_does_not_verify_keeps_the_original_and_is_counted() {
    for mode in [Mode::Corrupt, Mode::CorruptAtOnce] {
        let station = Station::new();
        let one = image("a.png", 40, 3000);
        let id = station.put(&one);
        let before = station.disk();
        let checksum = files::checksum_of(&fs::read(station.path_of(&one)).unwrap());
        station.set("c", compaction_policy(30));
        let events = station.events.subscribe(64);
        let retention = station.retention_with(Some(station.fake(mode)));
        let record = run(&retention);
        assert_eq!(record.outcome, Some(Outcome::Completed), "{mode:?}");
        assert_eq!((record.files_removed, record.errors), (0, 1), "{mode:?}");
        // The original is where it was, byte for byte, and no other file is left.
        assert_eq!(station.disk(), before, "{mode:?}");
        let state = station.state(&id);
        assert_eq!(state.checksum, checksum);
        assert_eq!(state.compacted_at, None);
        assert_eq!(state.skipped.as_deref(), Some("verify_failed"));
        assert_eq!(state.format.as_deref(), Some("png"));
        // Counted, published as a verification failure, and the file is not tried again.
        assert_eq!(retention.status().compaction_verify_failed, 1, "{mode:?}");
        assert!(
            std::iter::from_fn(|| events.try_recv())
                .any(|d| matches!(d.event, RetentionEvent::VerifyFailed { .. })),
            "{mode:?}"
        );
        assert!(preview_ids(&retention).is_empty());
        let journal = station.journal();
        assert_eq!(journal.len(), 1);
        assert_eq!(journal[0].detail.as_deref(), Some("verify_failed"));
        assert_ne!(journal[0].outcome, "pending");
    }
}

#[test]
fn a_file_the_compactor_refuses_stays_as_received_and_is_marked() {
    let station = Station::new();
    let one = image("colour.png", 40, 3000);
    let id = station.put(&one);
    let before = station.disk();
    station.set("c", compaction_policy(30));
    let retention = station.retention_with(Some(station.fake(Mode::Refuse)));
    let record = run(&retention);
    assert_eq!(
        (record.files_skipped, record.files_removed, record.errors),
        (1, 0, 0)
    );
    assert_eq!(station.disk(), before);
    assert_eq!(
        station.state(&id).skipped.as_deref(),
        Some("unsupported_image")
    );
}

#[test]
fn a_damaged_original_is_never_compacted() {
    let station = Station::new();
    let one = image("a.png", 40, 3000);
    station.put(&one);
    // The file changed since the reference was written: its checksum no longer matches.
    let path = station.path_of(&one);
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(&path, permissions).unwrap();
    let mut bytes = fs::read(&path).unwrap();
    bytes[10] ^= 0xFF;
    fs::write(&path, &bytes).unwrap();
    station.set("c", compaction_policy(30));
    let fake = station.fake(Mode::Halve);
    let retention = station.retention_with(Some(fake.clone()));
    let record = run(&retention);
    assert_eq!((record.files_removed, record.errors), (0, 1));
    assert_eq!(fs::read(&path).unwrap(), bytes, "left exactly as it is");
    assert_eq!(fake.calls.load(Ordering::Relaxed), 0, "not even encoded");
}

#[test]
fn without_a_compactor_or_an_enabled_policy_no_file_is_touched() {
    let station = Station::new();
    station.put(&image("a.png", 40, 3000));
    let before = (station.disk(), station.rows());
    // No compactor: a compaction policy ends in error without reading anything.
    station.set("c", compaction_policy(30));
    let retention = station.retention_with(None);
    let record = run(&retention);
    assert_eq!(record.outcome, Some(Outcome::Error));
    assert_eq!(station.disk(), before.0);

    // A disabled policy is never run, by the scheduler either.
    let mut disabled = compaction_policy(30);
    disabled.enabled = false;
    station.set("c", disabled);
    let started = Retention::start(
        station.database.clone(),
        station.options(Some(station.fake(Mode::Halve))),
        &station.threads,
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(started.status().state, StandardState::Stopped);
    assert!(started.shutdown(Duration::from_secs(5)));
    assert_eq!(station.disk(), before.0);
    assert_eq!(station.rows().0, before.1.0);
}

#[test]
fn the_start_of_the_retention_settles_a_compaction_the_process_left_cut_and_says_so() {
    let station = Station::new();
    let one = image("a.png", 40, 3000);
    let id = station.put(&one);
    let original = fs::read(station.path_of(&one)).unwrap();
    station.set("c", compaction_policy(30));
    // The process ends while the new file is verified: the journal is `pending`, the new file is
    // beside the original, the run record is left open.
    let crashing = station.retention_with(Some(station.fake(Mode::Crash)));
    let crashed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        crashing.run_now_blocking("c", Trigger::Scheduled, &StopToken::new())
    }));
    assert!(crashed.is_err());
    assert_eq!(station.journal()[0].outcome, "pending");
    let new_file = station
        .path_of(&one)
        .with_file_name(format!(".a.png{NEW_SUFFIX}"));
    assert!(new_file.exists());

    let events = station.events.subscribe(16);
    let started = Retention::start(
        station.database.clone(),
        station.options(None),
        &station.threads,
    )
    .unwrap();
    assert!(std::iter::from_fn(|| events.try_recv()).any(|d| matches!(
        d.event,
        RetentionEvent::CompactionRecovered {
            action: "restored",
            ..
        }
    )));
    assert!(started.shutdown(Duration::from_secs(5)));
    assert_eq!(fs::read(station.path_of(&one)).unwrap(), original);
    assert!(!new_file.exists());
    assert!(
        !station
            .path_of(&one)
            .with_file_name(format!(".a.png{BACKUP_SUFFIX}"))
            .exists()
    );
    assert_eq!(station.state(&id).format.as_deref(), Some("png"));
    assert_eq!(station.journal()[0].outcome, "failed");
}

#[test]
fn the_journal_and_the_new_columns_are_part_of_the_logical_export() {
    let station = Station::new();
    station.put(&image("a.png", 40, 3000));
    station.set("c", compaction_policy(30));
    run(&station.retention_with(Some(station.fake(Mode::Halve))));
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
    for part in [
        "\"retention_compactions\"",
        "received_checksum",
        "pixel_checksum",
        "compacted_at",
    ] {
        assert!(text.contains(part), "{part}");
    }
}
