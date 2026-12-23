// SPDX-License-Identifier: GPL-3.0-or-later

//! Reduced-fidelity archival (task 224) in the storage retention, with a stand-in reducer (the real
//! one, with real images, is exercised by `crates/swr-image/tests/reduction.rs`; the steps of a
//! replacement cut by a stop are settled in the unit tests of `src/compaction.rs`): what is eligible
//! and what is not, the preview that lists exactly what the run reduces and changes nothing, the
//! audit (run, journal, history, `reduction` column, index status, dimensions and format), the
//! renditions of the product deleted, and that nothing is touched without an enabled policy.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use swr_config::{
    ReduceEncoding, ReduceParams, RetentionAction, RetentionArea, RetentionCriterion,
    RetentionPolicy,
};
use swr_core::{EventBus, StandardState, StopToken, ThreadManager};
use swr_storage::Area;
use swr_storage::ProductRemoved;
use swr_storage::compaction::{self, JournalEntry, State};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::files::{self, FileReference};
use swr_storage::history;
use swr_storage::index::{self, IndexEntry, Media, ReceptionStatus};
use swr_storage::retention::{
    self, CompactRefusal, Compacted, Compactor, Outcome, PolicySet, Reduced, Retention,
    RetentionEvent, RetentionOptions, Trigger,
};

const DAY: Duration = Duration::from_hours(24);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// The reduced file is a third of the size.
    Third,
    /// The reduced file is as large as the original.
    Same,
    /// The reducer does not take the image.
    Refuse,
}

/// A reducer that needs no image: it keeps the first third of the bytes as a "JPEG".
struct Fake {
    mode: Mode,
    calls: AtomicU32,
}

impl Compactor for Fake {
    fn compact(&self, _: Vec<u8>) -> Result<Compacted, CompactRefusal> {
        Err(CompactRefusal::Unsupported("not_used"))
    }

    fn pixel_checksum(&self, _: Vec<u8>, _: u8) -> Result<String, CompactRefusal> {
        Err(CompactRefusal::Unsupported("not_used"))
    }

    fn reduce(&self, original: Vec<u8>, _: ReduceParams) -> Result<Reduced, CompactRefusal> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let bytes = match self.mode {
            Mode::Refuse => return Err(CompactRefusal::Unsupported("unsupported_original")),
            Mode::Same => original,
            Mode::Third => {
                let mut third = vec![0xFF, 0xD8, 0xFF];
                third.extend_from_slice(&original[..original.len() / 3 - 3]);
                third
            }
        };
        Ok(Reduced {
            bytes,
            format: "jpeg",
            width: 5,
            height: 5,
            previous_width: 10,
            previous_height: 10,
            depth: 8,
            tone_mapped: false,
        })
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

impl Station {
    fn reduced(&self, id: &str) -> bool {
        compaction::reduction_blocking(&self.database, id)
            .unwrap()
            .is_some()
    }
}

const JPEG_85: ReduceParams = ReduceParams {
    scale_divisor: 2,
    encoding: ReduceEncoding::Jpeg(85),
};

fn reduce_policy(days: u64, params: ReduceParams) -> RetentionPolicy {
    RetentionPolicy {
        name: "reduce".to_owned(),
        enabled: true,
        action: RetentionAction::Reduce(params),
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
fn only_an_image_old_enough_unprotected_and_not_reduced_is_selected() {
    let station = Station::new();
    let png = station.put(&image("ok.png", 40, 4000));
    let sixteen = station.put(&Image {
        depth: Some(16),
        ..image("sixteen.png", 41, 4000)
    });
    let webp = station.put(&Image {
        format: "webp",
        ..image("compacted.png", 42, 4000)
    });
    // Everything below is left alone, each for its reason.
    station.put(&image("recent.png", 5, 4000));
    station.put(&Image {
        format: "txt",
        media: Media::Other,
        ..image("note.txt", 40, 4000)
    });
    station.put(&Image {
        format: "jpeg",
        ..image("graphic.jpg", 40, 4000)
    });
    station.put(&Image {
        status: ReceptionStatus::InProgress,
        ..image("in-flight.png", 40, 4000)
    });
    station.put(&Image {
        status: ReceptionStatus::Reduced,
        ..image("reduced.png", 40, 4000)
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
    // An original a derived version was made from in the last 24 hours is kept for now.
    let source = station.put(&image("source.png", 50, 4000));
    station.put(&Image {
        parent: Some(source),
        stored_at: Some(SystemTime::now() - Duration::from_hours(2)),
        ..image("made-from-source.png", 1, 100)
    });
    // One made from it long ago does not hold it back.
    let old_source = station.put(&image("old-source.png", 60, 4000));
    station.put(&Image {
        parent: Some(old_source.clone()),
        stored_at: Some(SystemTime::now() - Duration::from_hours(72)),
        ..image("made-from-old-source.png", 1, 100)
    });
    station.set("c", reduce_policy(30, JPEG_85));
    let retention = station.retention_with(Some(station.fake(Mode::Third)));
    // Oldest first.
    assert_eq!(
        preview_ids(&retention),
        [
            old_source.clone(),
            webp.clone(),
            sixteen.clone(),
            png.clone()
        ]
    );

    // The lossless encoding holds 8 bits: the 16-bit image is not selected for it.
    station.set(
        "c",
        reduce_policy(
            30,
            ReduceParams {
                scale_divisor: 2,
                encoding: ReduceEncoding::WebpLossless,
            },
        ),
    );
    assert_eq!(preview_ids(&retention), [old_source, webp, png]);
}

#[test]
fn the_preview_writes_nothing_and_lists_exactly_what_the_run_reduces() {
    let station = Station::new();
    let images: Vec<Image> = (0..7)
        .map(|i| image(&format!("f{i}.png"), 100 - i, 2000 + 100 * i as usize))
        .collect();
    let ids: Vec<String> = images.iter().map(|i| station.put(i)).collect();
    station.set("c", reduce_policy(10, JPEG_85));
    let fake = station.fake(Mode::Third);
    let retention = station.retention_with(Some(fake.clone()));
    let disk = station.disk();
    let rows = station.rows();

    let (digest, evaluation) = retention.preview_blocking("c", 0, 200).unwrap();
    assert_eq!(digest.len(), 32);
    assert_eq!(evaluation.count, 7);
    let estimate = evaluation.estimate.clone().unwrap();
    assert_eq!(estimate.samples, 5);
    assert!(estimate.sample_bytes_after < estimate.sample_bytes_before);
    assert!(estimate.saving_bytes > 0 && estimate.saving_bytes < evaluation.total_bytes);
    assert_eq!(fake.calls.load(Ordering::Relaxed), 5);
    // Only the first page of a preview pays for it.
    let (_, second) = retention.preview_blocking("c", 3, 3).unwrap();
    assert_eq!(second.estimate, None);
    assert_eq!(station.disk(), disk);
    assert_eq!(station.rows(), rows);
    let listed: Vec<String> = evaluation.items.iter().map(|c| c.id.clone()).collect();
    assert_eq!(listed, ids, "oldest first");

    let record = run(&retention);
    assert_eq!(record.outcome, Some(Outcome::Completed));
    assert_eq!(
        (record.files_removed, record.files_skipped, record.errors),
        (7, 0, 0)
    );
    assert_eq!(record.action, "reduce");
    // The files the run reduced are the files the preview listed.
    let reduced: Vec<String> = station
        .references()
        .into_iter()
        .filter(|id| station.reduced(id))
        .collect();
    let mut sorted = listed;
    sorted.sort();
    assert_eq!(reduced, sorted);
    // Nothing is selected again, whatever the parameters.
    assert!(preview_ids(&retention).is_empty());
}

#[test]
fn a_reduced_file_is_replaced_audited_and_its_renditions_are_dropped() {
    let station = Station::new();
    let one = image("a.png", 40, 3000);
    let id = station.put(&one);
    let original = fs::read(station.path_of(&one)).unwrap();
    // The cache of the product: a thumbnail and a rendition made from the original.
    let cache = station.root.join("cache");
    let rendition = swr_storage::cache::rendition_directory(&cache, &id).unwrap();
    fs::create_dir_all(&rendition).unwrap();
    fs::write(rendition.join("preview-1024.jpg"), b"old preview").unwrap();
    let thumbnail = swr_storage::cache::thumbnail_path(&cache, &id, 256).unwrap();
    fs::create_dir_all(thumbnail.parent().unwrap()).unwrap();
    fs::write(&thumbnail, b"old thumbnail").unwrap();
    station.set("c", reduce_policy(30, JPEG_85));
    let events = station.events.subscribe(64);
    let retention = station.retention_with(Some(station.fake(Mode::Third)));
    let record = run(&retention);
    assert_eq!(record.outcome, Some(Outcome::Completed));
    assert_eq!(record.files_removed, 1);
    assert_eq!(record.bytes_released, 3000 - 1000);

    let stored = fs::read(station.path_of(&one)).unwrap();
    assert_eq!(stored.len(), 1000);
    assert!(stored.starts_with(&[0xFF, 0xD8, 0xFF]));
    let state = station.state(&id);
    assert_eq!((state.size, state.format.as_deref()), (1000, Some("jpeg")));
    assert_eq!(state.checksum, files::checksum_of(&stored));
    assert_eq!(state.received_checksum, None);
    assert_eq!(state.pixel_checksum, None);
    let info = compaction::reduction_blocking(&station.database, &id)
        .unwrap()
        .unwrap();
    assert_eq!(info.previous.bytes, 3000);
    assert_eq!(info.previous.checksum, files::checksum_of(&original));
    assert_eq!((info.width, info.height), (5, 5));
    assert!(
        history::list_blocking(&station.database, &id, 50)
            .unwrap()
            .iter()
            .any(|entry| entry.kind == history::KIND_REDUCED
                && entry.detail.contains("\"scaleDivisor\":2")
                && entry.detail.contains("\"quality\":85"))
    );
    assert_eq!(station.journal()[0].outcome, "compacted");
    // The product is a reduced one now, with the dimensions of the new file.
    let product = index::get_blocking(&station.database, &id)
        .unwrap()
        .unwrap();
    assert_eq!(product.entry.status, ReceptionStatus::Reduced);
    assert_eq!(
        (
            product.entry.width,
            product.entry.height,
            product.entry.bit_depth
        ),
        (Some(5), Some(5), Some(8))
    );
    // The renditions made from the original are gone (the readers rebuild them on demand).
    assert!(!rendition.exists());
    assert!(!thumbnail.exists());
    // A `Storage` event per file.
    assert!(std::iter::from_fn(|| events.try_recv()).any(|d| matches!(
        d.event,
        RetentionEvent::Compacted {
            before: 3000,
            after: 1000,
            ..
        }
    )));
}

#[test]
fn a_reduction_that_saves_too_little_or_is_refused_keeps_the_original() {
    let station = Station::new();
    let one = image("a.png", 40, 3000);
    let id = station.put(&one);
    let original = fs::read(station.path_of(&one)).unwrap();
    station.set("c", reduce_policy(30, JPEG_85));
    for mode in [Mode::Same, Mode::Refuse] {
        let retention = station.retention_with(Some(station.fake(mode)));
        let record = run(&retention);
        assert_eq!(
            (record.files_removed, record.files_skipped, record.errors),
            (0, 1, 0),
            "{mode:?}"
        );
        assert_eq!(fs::read(station.path_of(&one)).unwrap(), original);
        assert!(!station.reduced(&id));
        // Not tried again under these parameters; a change of them tries it again.
        assert!(preview_ids(&retention).is_empty(), "{mode:?}");
        station.set(
            "c",
            reduce_policy(
                30,
                ReduceParams {
                    scale_divisor: if mode == Mode::Same { 4 } else { 1 },
                    encoding: ReduceEncoding::Jpeg(70),
                },
            ),
        );
        assert_eq!(
            preview_ids(&retention),
            std::slice::from_ref(&id),
            "{mode:?}"
        );
    }
}

#[test]
fn without_a_reducer_or_an_enabled_policy_no_file_is_touched() {
    let station = Station::new();
    station.put(&image("a.png", 40, 3000));
    let before = (station.disk(), station.rows());
    station.set("c", reduce_policy(30, JPEG_85));
    let retention = station.retention_with(None);
    let record = run(&retention);
    assert_eq!(record.outcome, Some(Outcome::Error));
    assert_eq!(station.disk(), before.0);

    let mut disabled = reduce_policy(30, JPEG_85);
    disabled.enabled = false;
    station.set("c", disabled);
    let started = Retention::start(
        station.database.clone(),
        station.options(Some(station.fake(Mode::Third))),
        &station.threads,
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(started.status().state, StandardState::Stopped);
    assert!(started.shutdown(Duration::from_secs(5)));
    assert_eq!(station.disk(), before.0);
    assert_eq!(station.rows().0, before.1.0);
}
