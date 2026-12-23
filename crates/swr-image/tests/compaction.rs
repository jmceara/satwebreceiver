// SPDX-License-Identifier: GPL-3.0-or-later

//! Lossless compaction (task 223) through the public API of `swr-image`: the compactor of the
//! storage retention gives the same pixels back, refuses what it does not take, and what it stores
//! is read by the readers of originals (the rendition decoder, the index extraction) as the picture
//! it was. The measurement at the end is run by hand on the images of the reference data:
//! `SWR_COMPACTION_SAMPLES=<directory of PNG files> cargo test -p swr-image --release --test
//! compaction -- --ignored --nocapture measure`.

// The measurement prints its figures: it is run by hand, alone.
#![allow(clippy::unwrap_used, clippy::panic, clippy::print_stdout)]
// Pixel values of synthetic test images and percentages of file sizes.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::too_many_lines
)]

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use swr_image::compaction::{self, ImageCompactor, is_webp, webp_dimensions};
use swr_image::extract::{self, HEAD_BYTES};
use swr_image::rendition::decode;
use swr_storage::retention::{CompactRefusal, Compactor};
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

fn reference(path: &str) -> FileReference {
    FileReference {
        area: Area::Products,
        path: path.to_owned(),
        size: 1,
        checksum: "00".repeat(32),
        layout_version: 1,
        satellite: Some("goes-19".to_owned()),
        plugin: "goes-hrit".to_owned(),
        product_type: "image-abi".to_owned(),
        product_time: SystemTime::UNIX_EPOCH,
        time_from_reception: false,
        stored_at: SystemTime::UNIX_EPOCH,
        reception: None,
        parent_id: None,
    }
}

#[test]
fn the_compactor_keeps_every_pixel_and_the_readers_of_originals_read_the_result() {
    let original = gray_png(300, 200, 8, |x, y| {
        if x < 120 {
            30
        } else {
            ((x * 3 + y) % 180) as u8
        }
    });
    let compactor = ImageCompactor;
    let made = compactor.compact(original.clone()).unwrap();
    assert!(is_webp(&made.bytes));
    assert_eq!(made.format, "webp");
    assert!(made.bytes.len() < original.len());
    // The checksum of the pixels is the same for the file received and the file that replaces it.
    assert_eq!(
        compactor.pixel_checksum(original.clone(), 8).unwrap(),
        made.pixel_checksum
    );
    assert_eq!(
        compactor.pixel_checksum(made.bytes.clone(), 8).unwrap(),
        made.pixel_checksum
    );
    // The renditions read the compacted file as the same picture.
    assert_eq!(
        decode::decode(made.bytes.clone()).unwrap(),
        decode::decode(original).unwrap()
    );
    // The index reads it as a WebP image of the same size; the bit depth stays that of the record.
    let record = extract::Record::parse(
        "format=swr-product-record/1\nimage.format=png\nimage.columns=300\nimage.lines=200\nimage.png_bit_depth=8\n",
    )
    .unwrap();
    let entry = extract::extract(
        &reference("goes-19/2026/11/01/image-abi/a.png"),
        Some(&record),
        &made.bytes[..HEAD_BYTES],
        SystemTime::UNIX_EPOCH,
    );
    assert_eq!(entry.format.as_deref(), Some("webp"));
    assert_eq!(
        (entry.width, entry.height, entry.bit_depth),
        (Some(300), Some(200), Some(8))
    );
    assert_eq!(webp_dimensions(&made.bytes[..HEAD_BYTES]), Some((300, 200)));
    // Without a record the file is still an image of its own size.
    let alone = extract::extract(
        &reference("x/a.png"),
        None,
        &made.bytes[..HEAD_BYTES],
        SystemTime::UNIX_EPOCH,
    );
    assert_eq!(alone.format.as_deref(), Some("webp"));
    assert_eq!((alone.width, alone.height), (Some(300), Some(200)));
}

#[test]
fn what_the_compaction_does_not_take_is_refused_as_unsupported_and_left_alone() {
    let compactor = ImageCompactor;
    // 16 bits.
    let mut sixteen = gray_png(16, 16, 8, |x, y| (x + y) as u8);
    sixteen[24] = 16;
    assert!(matches!(
        compactor.compact(sixteen),
        Err(CompactRefusal::Unsupported(_) | CompactRefusal::Failed(_))
    ));
    // Not an image at all.
    assert!(compactor.compact(b"not a png".to_vec()).is_err());
    assert!(
        compactor
            .pixel_checksum(b"RIFFxxxxWEBPjunk".to_vec(), 8)
            .is_err()
    );
}

/// The images of the reference data, as PNG files in a directory: sizes, times and the saving.
#[test]
#[ignore = "run by hand on the PNG files of the reference data (SWR_COMPACTION_SAMPLES)"]
fn measure_the_reference_images() {
    let dir = PathBuf::from(
        std::env::var_os("SWR_COMPACTION_SAMPLES").expect("SWR_COMPACTION_SAMPLES is not set"),
    );
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "png"))
        .collect();
    files.sort();
    let mut total = (0_u64, 0_u64);
    println!(
        "| Image | Pixels | PNG | WebP lossless | Saving | Encode and verify | Decode of the WebP |"
    );
    println!("|---|---|---|---|---|---|---|");
    for file in files {
        let original = std::fs::read(&file).unwrap();
        let started = Instant::now();
        let made = compaction::compact(original.clone()).unwrap();
        let encode: Duration = started.elapsed();
        let started = Instant::now();
        let (w, h, _) = compaction::decode_display(&made.webp).unwrap();
        let decoded = started.elapsed();
        let (before, after) = (original.len() as u64, made.webp.len() as u64);
        total.0 += before;
        total.1 += after;
        println!(
            "| {} | {w} x {h} | {before} | {after} | {:.1} % | {:.2} s | {:.2} s |",
            file.file_name().unwrap().to_string_lossy(),
            100.0 * (before as f64 - after as f64) / before as f64,
            encode.as_secs_f64(),
            decoded.as_secs_f64()
        );
        assert_eq!(
            compaction::pixel_checksum_of(made.webp, 8).unwrap(),
            made.pixel_checksum
        );
    }
    println!(
        "| total | | {} | {} | {:.1} % | | |",
        total.0,
        total.1,
        100.0 * (total.0 as f64 - total.1 as f64) / total.0 as f64
    );
}

// ---- The retention, the index and the renditions with real images. ----

use std::collections::BTreeMap;
use std::sync::Arc;

use swr_config::{RetentionAction, RetentionArea, RetentionCriterion, RetentionPolicy};
use swr_core::{EventBus, StandardState, StopToken, ThreadManager};
use swr_image::{
    ContentPlan, ImageIndex, RenditionLookup, RenditionSettings, ThumbnailLookup, WorkerOptions,
};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::files;
use swr_storage::index::{self, IndexedProduct};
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
            .insert("compact".to_owned(), policy);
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

#[test]
fn a_real_image_is_compacted_with_identical_pixels_and_every_reader_follows() {
    let station = Station::new();
    let original = scene(200, 120);
    let received = files::checksum_of(&original);
    let product = station.put(&original);
    assert_eq!(product.entry.format.as_deref(), Some("png"));
    assert_eq!(product.entry.bit_depth, Some(8));

    // The renditions made from the received file.
    let preview = station.preview(&product);
    let thumbnail = station.thumbnail(&product);
    let tile = station.tile(&product, 0, 0, 0);
    let pyramids = station.index.rendition_status().pyramids;
    assert_eq!(pyramids, 1);

    // The run.
    let retention = station.retention(RetentionPolicy {
        name: "compact".to_owned(),
        enabled: true,
        action: RetentionAction::CompactLossless,
        area: RetentionArea::Products,
        satellites: Vec::new(),
        product_types: Vec::new(),
        statuses: Vec::new(),
        rule: None,
        criterion: RetentionCriterion::days(30),
        schedule: None,
    });
    let events = station.events.subscribe(32);
    let record = retention
        .run_now_blocking("compact", Trigger::Manual, &StopToken::new())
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

    // The file is WebP, smaller, and decodes to exactly the pixels of the PNG that was received.
    let path = station.data.join("products").join(RELATIVE);
    let stored = std::fs::read(&path).unwrap();
    assert!(is_webp(&stored));
    assert!(stored.len() < original.len());
    assert_eq!(
        record.bytes_released,
        (original.len() - stored.len()) as u64
    );
    assert_eq!(
        compaction::pixel_checksum_of(stored.clone(), 8).unwrap(),
        compaction::pixel_checksum_of(original.clone(), 8).unwrap()
    );
    let compacted = station.product();
    assert_eq!(compacted.checksum, files::checksum_of(&stored));
    assert_eq!(
        compacted.received_checksum.as_deref(),
        Some(received.as_str())
    );
    assert_eq!(compacted.entry.format.as_deref(), Some("webp"));
    assert_eq!(
        (
            compacted.entry.width,
            compacted.entry.height,
            compacted.entry.bit_depth
        ),
        (Some(200), Some(120), Some(8))
    );
    let state = swr_storage::compaction::state_blocking(&station.database, &compacted.entry.id)
        .unwrap()
        .unwrap();
    assert_eq!(
        state.pixel_checksum,
        Some(compaction::pixel_checksum_of(original.clone(), 8).unwrap())
    );

    // The renditions are not regenerated: they are served from the cache as they were, and the
    // pyramid made from the received bytes is still current.
    assert_eq!(station.preview(&compacted), preview);
    assert_eq!(station.thumbnail(&compacted), thumbnail);
    assert_eq!(station.tile(&compacted, 0, 0, 0), tile);
    assert_eq!(station.index.rendition_status().pyramids, pyramids);
    // ... and when they are made again, from the WebP, they are the same bytes: the same pixels.
    std::fs::remove_dir_all(station.data.join("cache")).unwrap();
    assert_eq!(station.preview(&compacted), preview);
    assert_eq!(station.thumbnail(&compacted), thumbnail);
    assert_eq!(station.tile(&compacted, 0, 0, 0), tile);

    // The original of the product is served as WebP, with the checksum of what is stored.
    match station.index.content(&compacted, ContentPlan::Original) {
        RenditionLookup::Ready(content) => {
            assert_eq!(content.content_type, "image/webp");
            assert_eq!(content.bytes, stored);
        }
        other => panic!("{other:?}"),
    }
    let export = station.index.open_original(&compacted).unwrap();
    assert_eq!(export.content_type, "image/webp");
    assert_eq!(
        export.checksum.as_deref(),
        Some(compacted.checksum.as_str())
    );
    assert!(
        std::path::Path::new(&export.file_name)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("webp")),
        "{}",
        export.file_name
    );

    // Re-indexing accepts the compacted file: nothing is reported damaged, nothing changes.
    let report = station.reindex();
    assert_eq!(
        (
            report.unparsable_count,
            report.errors,
            report.updated,
            report.indexed
        ),
        (0, 0, 0, 0),
        "{report:?}"
    );
    assert_eq!(station.product().entry.format.as_deref(), Some("webp"));
    // Not tried again.
    let again = retention
        .run_now_blocking("compact", Trigger::Manual, &StopToken::new())
        .unwrap();
    assert_eq!((again.files_removed, again.files_skipped), (0, 0));
}

#[test]
fn an_image_that_does_not_shrink_enough_is_kept_as_received() {
    let station = Station::new();
    // Noise: lossless WebP cannot do better than the PNG.
    let mut state = 12_345_u32;
    let original = gray_png(120, 100, 8, move |_, _| {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (state >> 16) as u8
    });
    station.put(&original);
    let retention = station.retention(RetentionPolicy {
        name: "compact".to_owned(),
        enabled: true,
        action: RetentionAction::CompactLossless,
        area: RetentionArea::Products,
        satellites: Vec::new(),
        product_types: Vec::new(),
        statuses: Vec::new(),
        rule: None,
        criterion: RetentionCriterion::days(30),
        schedule: None,
    });
    let record = retention
        .run_now_blocking("compact", Trigger::Manual, &StopToken::new())
        .unwrap();
    assert_eq!(
        (record.files_removed, record.files_skipped, record.errors),
        (0, 1, 0)
    );
    let path = station.data.join("products").join(RELATIVE);
    assert_eq!(std::fs::read(path).unwrap(), original, "byte for byte");
    assert_eq!(station.product().entry.format.as_deref(), Some("png"));
}

/// An 8-bit RGB (3) or RGBA (4) PNG, every row unfiltered.
fn colour_png(width: usize, height: usize, channels: usize) -> Vec<u8> {
    let mut raw = Vec::new();
    for y in 0..height {
        raw.push(0);
        for x in 0..width {
            let pixel = [(x * 3) as u8, (y * 5) as u8, 90, 255];
            raw.extend_from_slice(&pixel[..channels]);
        }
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
    ihdr.extend_from_slice(&[8, if channels == 4 { 6 } else { 2 }, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(
        b"IDAT",
        &miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6),
    );
    chunk(b"IEND", &[]);
    png
}

/// A colour image (a colour version, task 251) is never compacted: the compactor refuses it as
/// unsupported, the retention leaves the file byte for byte as it is, and its renditions still work.
#[test]
fn a_colour_image_is_left_as_stored_by_the_compaction() {
    let compactor = ImageCompactor;
    for channels in [3, 4] {
        let original = colour_png(40, 30, channels);
        assert!(matches!(
            compactor.compact(original.clone()),
            Err(CompactRefusal::Unsupported(_))
        ));
        assert!(matches!(
            compactor.pixel_checksum(original, 8),
            Err(CompactRefusal::Unsupported(_))
        ));
    }
    let station = Station::new();
    let original = colour_png(200, 120, 3);
    let product = station.put(&original);
    assert_eq!(product.entry.bit_depth, Some(8));
    let thumbnail = station.thumbnail(&product);
    assert_eq!(thumbnail[25], 2, "an RGB thumbnail");
    let retention = station.retention(RetentionPolicy {
        name: "compact".to_owned(),
        enabled: true,
        action: RetentionAction::CompactLossless,
        area: RetentionArea::Products,
        satellites: Vec::new(),
        product_types: Vec::new(),
        statuses: Vec::new(),
        rule: None,
        criterion: RetentionCriterion::days(30),
        schedule: None,
    });
    let record = retention
        .run_now_blocking("compact", Trigger::Manual, &StopToken::new())
        .unwrap();
    assert_eq!(
        (record.files_removed, record.files_skipped, record.errors),
        (0, 1, 0)
    );
    let path = station.data.join("products").join(RELATIVE);
    assert_eq!(std::fs::read(path).unwrap(), original, "byte for byte");
    let after = station.product();
    assert_eq!(after.entry.format.as_deref(), Some("png"));
    assert_eq!(after.checksum, product.checksum);
    assert_eq!(after.received_checksum, None);
    // Not tried again, and the picture is still there.
    let again = retention
        .run_now_blocking("compact", Trigger::Manual, &StopToken::new())
        .unwrap();
    assert_eq!((again.files_removed, again.files_skipped), (0, 0));
    assert_eq!(station.thumbnail(&after), thumbnail);
}
