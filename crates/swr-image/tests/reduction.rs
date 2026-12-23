// SPDX-License-Identifier: GPL-3.0-or-later

//! Reduced-fidelity archival (task 224) with real images: the reducer of the storage retention
//! writes a JPEG or a lossless WebP of the stated dimensions, the index row is marked `reduced` with
//! the new size and survives a re-indexing, the renditions of the product are made again from the
//! reduced file, and the original is served as what it is now.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::too_many_lines
)]

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use swr_image::compaction::{self, ImageCompactor, is_webp};
use swr_storage::{Area, files::FileReference};

fn crc32(parts: &[&[u8]]) -> u32 {
    let mut c = 0xFFFF_FFFF_u32;
    for part in parts {
        for &byte in *part {
            c ^= u32::from(byte);
            for _ in 0..8 {
                c = if c & 1 == 1 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
        }
    }
    c ^ 0xFFFF_FFFF
}

/// An 8-bit (or fewer) grayscale PNG with the filter of each row chosen by `filter`.
fn gray_png(
    width: usize,
    height: usize,
    depth: u8,
    mut value: impl FnMut(usize, usize) -> u8,
) -> Vec<u8> {
    let row_bytes = (width * usize::from(depth)).div_ceil(8);
    let mut raw = Vec::new();
    for y in 0..height {
        raw.push(0);
        let mut row = vec![0_u8; row_bytes];
        for x in 0..width {
            let v = value(x, y) & u8::try_from((1_u32 << depth) - 1).unwrap();
            if depth == 8 {
                row[x] = v;
            } else {
                let per_byte = 8 / usize::from(depth);
                row[x / per_byte] |= v << (8 - usize::from(depth) * (x % per_byte + 1));
            }
        }
        raw.extend_from_slice(&row);
    }
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        png.extend_from_slice(&u32::try_from(data.len()).unwrap().to_be_bytes());
        png.extend_from_slice(kind);
        png.extend_from_slice(data);
        png.extend_from_slice(&crc32(&[kind, data]).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&u32::try_from(width).unwrap().to_be_bytes());
    ihdr.extend_from_slice(&u32::try_from(height).unwrap().to_be_bytes());
    ihdr.extend_from_slice(&[depth, 0, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(
        b"IDAT",
        &miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6),
    );
    chunk(b"IEND", &[]);
    png
}

use std::collections::BTreeMap;
use std::sync::Arc;

use swr_config::{
    ReduceEncoding, ReduceParams, RetentionAction, RetentionArea, RetentionCriterion,
    RetentionPolicy,
};
use swr_core::{EventBus, StandardState, StopToken, ThreadManager};
use swr_image::{
    ContentPlan, ImageIndex, RenditionLookup, RenditionSettings, ThumbnailLookup, WorkerOptions,
};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::files;
use swr_storage::index::{self, IndexedProduct, ReceptionStatus};
use swr_storage::retention::{
    Outcome, PolicySet, Retention, RetentionEvent, RetentionOptions, Trigger,
};
use swr_storage::{ProductRemoved, ProductStored};

const PATIENCE: Duration = Duration::from_secs(60);
const DAY: Duration = Duration::from_hours(24);
const RELATIVE: &str = "goes-19/2023/11/14/image-abi/GOES19_FD_CH13.png";

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A scene with a flat sky and a smooth diagonal ramp, at 8 bits: what the predictors of lossless
/// WebP do well and a PNG without row filters does not.
fn scene(width: usize, height: usize) -> Vec<u8> {
    gray_png(width, height, 8, |x, y| {
        if x < width / 2 {
            40
        } else {
            ((x + y) % 200) as u8
        }
    })
}

/// Noise over a ramp: a PNG cannot compress it, a reduced JPEG is much smaller.
fn textured(width: usize, height: usize) -> Vec<u8> {
    let mut state = 4_242_u32;
    gray_png(width, height, 8, move |x, y| {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (((state >> 16) % 64) as usize + (x + y) % 128) as u8
    })
}

struct Station {
    _dir: tempfile::TempDir,
    data: PathBuf,
    threads: ThreadManager,
    database: Database,
    index: ImageIndex,
    policies: Arc<std::sync::Mutex<PolicySet>>,
    events: EventBus<RetentionEvent>,
    removed: EventBus<ProductRemoved>,
}

impl Station {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().to_path_buf();
        let threads = ThreadManager::new();
        let database = Database::open_config(
            &swr_config::Database::default(),
            &data,
            DatabaseOptions::default(),
            &threads,
            EventBus::new(),
        );
        assert_eq!(database.state(), StandardState::Running);
        let (products, cache) = (data.join("products"), data.join("cache"));
        let removed = EventBus::<ProductRemoved>::new();
        let index = ImageIndex::start(
            database.clone(),
            Arc::new(move |area| {
                if area == swr_storage::Area::Cache {
                    cache.clone()
                } else {
                    products.clone()
                }
            }),
            &EventBus::<ProductStored>::new(),
            &removed,
            64,
            WorkerOptions {
                renditions: Arc::new(|| RenditionSettings {
                    preview_max_side: 64,
                    tile_size: 32,
                    jpeg_quality: 85,
                    tiles_keep_days: 7,
                }),
                workers: 1,
                ..WorkerOptions::fixed(16)
            },
            &threads,
        )
        .unwrap();
        Self {
            _dir: dir,
            data,
            threads,
            database,
            index,
            policies: Arc::new(std::sync::Mutex::new(PolicySet {
                policies: BTreeMap::new(),
                interval: Duration::from_secs(3600),
            })),
            events: EventBus::new(),
            removed,
        }
    }

    /// A product stored two days ago, as the store would have left it, and indexed from its file.
    fn put(&self, bytes: &[u8]) -> IndexedProduct {
        let path = self.data.join("products").join(RELATIVE);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        std::fs::write(
            format!("{}.record", path.display()),
            "format=swr-product-record/1\nproduct=GOES19_FD_CH13.png\ntype=image-abi\n\
             status=complete\nimage.satellite=GOES-19\nimage.channel=13\nimage.region=FD\n\
             image.format=png\nimage.columns=200\nimage.lines=120\nimage.png_bit_depth=8\n",
        )
        .unwrap();
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&path, permissions).unwrap();
        let now = SystemTime::now();
        let reference = FileReference {
            area: Area::Products,
            path: RELATIVE.to_owned(),
            size: bytes.len() as u64,
            checksum: files::checksum_of(bytes),
            layout_version: 1,
            satellite: Some("goes-19".to_owned()),
            plugin: "goes-hrit".to_owned(),
            product_type: "image-abi".to_owned(),
            product_time: now - DAY * 40,
            time_from_reception: false,
            stored_at: now - DAY * 2,
            reception: None,
            parent_id: None,
        };
        assert!(files::record_blocking(&self.database, &reference).unwrap());
        self.reindex();
        self.product()
    }

    fn reindex(&self) -> swr_image::reindex::ReindexReport {
        self.index.reindex().unwrap();
        let mut report = None;
        wait("the re-indexing ends", || {
            report = self.index.reindex_report().filter(|r| {
                r.state == swr_image::reindex::ReindexState::Finished && r.finished_at.is_some()
            });
            report.is_some()
        });
        report.unwrap()
    }

    fn product(&self) -> IndexedProduct {
        let id = files::file_id(Area::Products, RELATIVE);
        index::get_blocking(&self.database, &id).unwrap().unwrap()
    }

    fn retention(&self, policy: RetentionPolicy) -> Retention {
        self.policies
            .lock()
            .unwrap()
            .policies
            .insert("reduce".to_owned(), policy);
        let (root, policies) = (self.data.clone(), Arc::clone(&self.policies));
        Retention::new(
            self.database.clone(),
            RetentionOptions {
                directories: Arc::new(move |area| root.join(area.name())),
                policies: Arc::new(move || policies.lock().unwrap().clone()),
                busy: Arc::new(|| false),
                removed: self.removed.clone(),
                events: self.events.clone(),
                compactor: Some(Arc::new(ImageCompactor)),
            },
        )
    }

    fn preview(&self, product: &IndexedProduct) -> Vec<u8> {
        let mut found = None;
        wait("the preview is made", || {
            if let RenditionLookup::Ready(preview) = self.index.preview(product) {
                found = Some(preview.jpeg);
            }
            found.is_some()
        });
        found.unwrap()
    }

    fn tile(&self, product: &IndexedProduct, z: u32, x: u32, y: u32) -> Vec<u8> {
        let mut found = None;
        wait("the tile is made", || {
            if let RenditionLookup::Ready(tile) = self.index.tile(product, z, x, y) {
                found = Some(tile.jpeg);
            }
            found.is_some()
        });
        found.unwrap()
    }

    fn thumbnail(&self, product: &IndexedProduct) -> Vec<u8> {
        let mut found = None;
        wait("the thumbnail is made", || {
            if let ThumbnailLookup::Ready { png, .. } = self.index.thumbnail(product) {
                found = Some(png);
            }
            found.is_some()
        });
        found.unwrap()
    }
}

impl Drop for Station {
    fn drop(&mut self) {
        let _ = self.index.shutdown();
        let _ = self.database.shutdown(Duration::from_secs(5));
        let _ = self.threads.shutdown(Duration::from_secs(5));
    }
}

fn policy(params: ReduceParams) -> RetentionPolicy {
    RetentionPolicy {
        name: "reduce".to_owned(),
        enabled: true,
        action: RetentionAction::Reduce(params),
        area: RetentionArea::Products,
        satellites: Vec::new(),
        product_types: Vec::new(),
        statuses: Vec::new(),
        rule: None,
        criterion: RetentionCriterion::days(30),
        schedule: None,
    }
}

fn run(station: &Station, params: ReduceParams) -> swr_storage::retention::RunRecord {
    let events = station.events.subscribe(32);
    let record = station
        .retention(policy(params))
        .run_now_blocking("reduce", Trigger::Manual, &StopToken::new())
        .unwrap();
    assert_eq!(record.outcome, Some(Outcome::Completed));
    assert_eq!(
        (record.files_removed, record.files_skipped, record.errors),
        (1, 0, 0),
        "{:?}",
        std::iter::from_fn(|| events.try_recv())
            .map(|d| d.event)
            .collect::<Vec<_>>()
    );
    record
}

#[test]
fn a_real_image_is_reduced_to_a_jpeg_and_every_reader_follows() {
    let station = Station::new();
    let original = textured(200, 120);
    let product = station.put(&original);
    // The renditions of the original: a tile pyramid of 200 x 120.
    let _ = station.preview(&product);
    let _ = station.thumbnail(&product);
    let _ = station.tile(&product, 0, 0, 0);
    let manifest = |p: &IndexedProduct| {
        let mut found = None;
        wait("the manifest", || {
            if let RenditionLookup::Ready(m) = station.index.tiles_manifest(p) {
                found = Some(m);
            }
            found.is_some()
        });
        found.unwrap()
    };
    assert_eq!(
        (manifest(&product).width, manifest(&product).height),
        (200, 120)
    );

    let params = ReduceParams {
        scale_divisor: 2,
        encoding: ReduceEncoding::Jpeg(85),
    };
    let record = run(&station, params);

    let path = station.data.join("products").join(RELATIVE);
    let stored = std::fs::read(&path).unwrap();
    assert!(stored.starts_with(&[0xFF, 0xD8, 0xFF]));
    assert!(stored.len() < original.len());
    assert_eq!(
        record.bytes_released,
        (original.len() - stored.len()) as u64
    );
    let reduced = station.product();
    assert_eq!(reduced.entry.status, ReceptionStatus::Reduced);
    assert_eq!(reduced.entry.format.as_deref(), Some("jpeg"));
    assert_eq!(
        (
            reduced.entry.width,
            reduced.entry.height,
            reduced.entry.bit_depth
        ),
        (Some(100), Some(60), Some(8))
    );
    assert_eq!(reduced.checksum, files::checksum_of(&stored));
    assert_eq!(reduced.received_checksum, None);
    let info = swr_storage::compaction::reduction_blocking(&station.database, &reduced.entry.id)
        .unwrap()
        .unwrap();
    assert_eq!(
        (
            info.scale_divisor,
            info.encoding.as_str(),
            info.quality,
            info.tone_mapped
        ),
        (2, "jpeg", Some(85), false)
    );
    assert_eq!((info.previous.width, info.previous.height), (200, 120));
    assert_eq!(info.previous.bytes, original.len() as u64);
    assert_eq!(info.previous.checksum, files::checksum_of(&original));

    // The renditions were dropped and are made again from the reduced file: a pyramid of 100 x 60.
    assert_eq!(
        (manifest(&reduced).width, manifest(&reduced).height),
        (100, 60)
    );
    let preview = station.preview(&reduced);
    assert!(preview.starts_with(&[0xFF, 0xD8, 0xFF]));
    assert!(
        station
            .thumbnail(&reduced)
            .starts_with(&[0x89, b'P', b'N', b'G'])
    );
    let _ = station.tile(&reduced, 0, 0, 0);

    // The original of the product is the reduced file, served as what it is.
    match station.index.content(&reduced, ContentPlan::Original) {
        RenditionLookup::Ready(content) => {
            assert_eq!(content.content_type, "image/jpeg");
            assert_eq!(content.bytes, stored);
        }
        other => panic!("{other:?}"),
    }

    // Re-indexing keeps the marker and the dimensions of what is stored, although the record that
    // was received says 200 x 120.
    let report = station.reindex();
    assert_eq!(
        (report.unparsable_count, report.errors, report.indexed),
        (0, 0, 0),
        "{report:?}"
    );
    let again = station.product();
    assert_eq!(again.entry.status, ReceptionStatus::Reduced);
    assert_eq!(
        (again.entry.width, again.entry.height),
        (Some(100), Some(60))
    );
    assert_eq!(again.entry.format.as_deref(), Some("jpeg"));

    // Not reduced twice.
    let second = station
        .retention(policy(params))
        .run_now_blocking("reduce", Trigger::Manual, &StopToken::new())
        .unwrap();
    assert_eq!(
        (second.files_removed, second.files_skipped, second.errors),
        (0, 0, 0)
    );
    assert_eq!(std::fs::read(&path).unwrap(), stored);
}

#[test]
fn a_lossless_reduction_is_a_webp_of_the_block_means() {
    let station = Station::new();
    let original = scene(200, 120);
    let image = swr_image::rendition::decode::decode(original.clone()).unwrap();
    let expected = swr_image::rendition::downscale::resize(&image, 50, 30);
    station.put(&original);
    run(
        &station,
        ReduceParams {
            scale_divisor: 4,
            encoding: ReduceEncoding::WebpLossless,
        },
    );
    let stored = std::fs::read(station.data.join("products").join(RELATIVE)).unwrap();
    assert!(is_webp(&stored));
    let (w, h, shown) = compaction::decode_display(&stored).unwrap();
    assert_eq!((w, h), (50, 30));
    assert_eq!(shown, expected.pixels);
    let reduced = station.product();
    assert_eq!(reduced.entry.status, ReceptionStatus::Reduced);
    assert_eq!(reduced.entry.format.as_deref(), Some("webp"));
    assert_eq!(
        (reduced.entry.width, reduced.entry.height),
        (Some(50), Some(30))
    );
    assert!(
        station
            .thumbnail(&reduced)
            .starts_with(&[0x89, b'P', b'N', b'G'])
    );
}
