// SPDX-License-Identifier: GPL-3.0-or-later

//! Image renditions (task 219) through the real product store, database and workers: the preview
//! made after indexing, the tile pyramid built on the first request and reused, renditions rebuilt
//! identically after the cache is deleted, the sweep that deletes only the tiles nobody asked for,
//! and the renditions of a removed product removed with it. The originals are compared by checksum
//! before and after. No real hardware is needed.

// The measurement at the end prints its figures: it is run by hand, alone.
#![allow(clippy::unwrap_used, clippy::panic, clippy::print_stdout)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use swr_core::{EventBus, StandardState, Subscription, ThreadManager};
use swr_image::rendition::pyramid::Manifest;
use swr_image::rendition::{NOT_LARGER_THAN_PREVIEW, decode, downscale, encode, pyramid};
use swr_image::{
    ImageIndex, IndexEvent, RenditionLookup, RenditionSettings, ThumbnailLookup, WorkerOptions,
};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::index::{self, IndexQuery, IndexedProduct, Media};
use swr_storage::{Area, ProductRemoved, ProductStore, StoreOptions, StoredProduct, cache};

const PATIENCE: Duration = Duration::from_secs(60);
/// 2023-11-14T22:13:20Z.
const BASE_TIME: u64 = 1_700_000_000;
const PREVIEW_SIDE: u32 = 64;
const TILE_SIZE: u32 = 32;
const DAY: Duration = Duration::from_hours(24);

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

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

/// A 16-bit grayscale PNG whose sample at `x`, `y` is `value(x, y)`.
fn png16(width: u32, height: u32, value: impl Fn(u32, u32) -> u16) -> Vec<u8> {
    let mut raw = Vec::new();
    for y in 0..height {
        raw.push(0);
        for x in 0..width {
            raw.extend_from_slice(&value(x, y).to_be_bytes());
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
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[16, 0, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(
        b"IDAT",
        &miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6),
    );
    chunk(b"IEND", &[]);
    png
}

/// A diagonal gradient over the whole 16-bit range.
fn gradient(width: u32, height: u32) -> Vec<u8> {
    png16(width, height, |x, y| {
        u16::try_from((u64::from(x + y) * 65_535) / u64::from(width + height)).unwrap()
    })
}

fn product(name: &str, minute: u64, bytes: Vec<u8>) -> StoredProduct {
    let time = UNIX_EPOCH + Duration::from_secs(BASE_TIME + minute * 60);
    let stamp = swr_storage::layout::utc_timestamp(time);
    StoredProduct {
        plugin: "goes-hrit".to_owned(),
        satellite: Some("goes-19".to_owned()),
        kind: "image-abi".to_owned(),
        name: name.to_owned(),
        bytes,
        record: format!(
            "format=swr-product-record/1\nproduct={name}\ntype=image-abi\nstatus=complete\n\
             image.satellite=GOES-19\nimage.channel=C13\nimage.region=Full Disk\n\
             image.time_utc={stamp}\nimage.format=png\n"
        ),
        received: time,
        product_time: Some(time),
        reception: Some("goes19-hrit".to_owned()),
    }
}

fn text(name: &str, minute: u64) -> StoredProduct {
    StoredProduct {
        kind: "emwin-text".to_owned(),
        record: format!("format=swr-product-record/1\nproduct={name}\nstatus=complete\n"),
        product_time: None,
        ..product(name, minute, b"WEATHER".to_vec())
    }
}

/// The size and the number of components a JPEG declares.
fn frame_of(jpeg: &[u8]) -> (u32, u32, u8) {
    assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);
    let mut at = 2;
    loop {
        assert_eq!(jpeg[at], 0xFF);
        let length = usize::from(u16::from_be_bytes([jpeg[at + 2], jpeg[at + 3]]));
        if jpeg[at + 1] == 0xC0 {
            return (
                u32::from(u16::from_be_bytes([jpeg[at + 7], jpeg[at + 8]])),
                u32::from(u16::from_be_bytes([jpeg[at + 5], jpeg[at + 6]])),
                jpeg[at + 9],
            );
        }
        at += 2 + length;
    }
}

fn files_of(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(dir: &Path, root: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, root, out);
            } else {
                let relative = path.strip_prefix(root).unwrap();
                out.insert(
                    relative.to_string_lossy().replace('\\', "/"),
                    std::fs::read(&path).unwrap(),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

struct Station {
    dir: Option<tempfile::TempDir>,
    data: PathBuf,
    threads: ThreadManager,
    database: Database,
    store: ProductStore,
    removed: EventBus<ProductRemoved>,
    index: ImageIndex,
    events: Subscription<IndexEvent>,
    quality: Arc<AtomicU8>,
}

impl Station {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().to_path_buf();
        Self::open(Some(dir), data)
    }

    /// Starts a station over `data`: a second one over the same directory is the application
    /// started again.
    fn open(dir: Option<tempfile::TempDir>, data: PathBuf) -> Self {
        let threads = ThreadManager::new();
        let database = Database::open_config(
            &swr_config::Database::default(),
            &data,
            DatabaseOptions::default(),
            &threads,
            EventBus::new(),
        );
        assert_eq!(database.state(), StandardState::Running);
        let root = data.join("products");
        let store = ProductStore::start_at(
            root.clone(),
            StoreOptions {
                database: Some(database.clone()),
                ..StoreOptions::new(64)
            },
            &threads,
        )
        .unwrap();
        let removed = EventBus::new();
        let cache = data.join("cache");
        let quality = Arc::new(AtomicU8::new(85));
        let setting = Arc::clone(&quality);
        let index = ImageIndex::start(
            database.clone(),
            Arc::new(move |area| {
                if area == Area::Cache {
                    cache.clone()
                } else {
                    root.clone()
                }
            }),
            &store.stored_events(),
            &removed,
            64,
            WorkerOptions {
                renditions: Arc::new(move || RenditionSettings {
                    preview_max_side: PREVIEW_SIDE,
                    tile_size: TILE_SIZE,
                    jpeg_quality: setting.load(Ordering::Relaxed),
                    tiles_keep_days: 7,
                }),
                workers: 2,
                ..WorkerOptions::fixed(16)
            },
            &threads,
        )
        .unwrap();
        let events = index.events().subscribe(1_024);
        Self {
            dir,
            data,
            threads,
            database,
            store,
            removed,
            index,
            events,
            quality,
        }
    }

    fn cache(&self) -> PathBuf {
        self.data.join("cache")
    }

    fn offer(&self, product: StoredProduct) -> IndexedProduct {
        let name = product.name.clone();
        let mut product = Some(product);
        wait("the store takes the product", || {
            match self.store.offer(product.take().unwrap()) {
                Ok(()) => true,
                Err(back) => {
                    product = Some(back);
                    false
                }
            }
        });
        let mut found = None;
        wait("the product is indexed", || {
            found = self.all().into_iter().find(|p| p.path.ends_with(&name));
            found.is_some()
        });
        found.unwrap()
    }

    fn all(&self) -> Vec<IndexedProduct> {
        let query = IndexQuery {
            limit: 200,
            ..IndexQuery::default()
        };
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(index::list(&self.database, &query))
            .unwrap()
            .items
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

    fn manifest(&self, product: &IndexedProduct) -> Manifest {
        let mut found = None;
        wait("the pyramid is built", || {
            if let RenditionLookup::Ready(manifest) = self.index.tiles_manifest(product) {
                found = Some(manifest);
            }
            found.is_some()
        });
        found.unwrap()
    }

    fn tile(&self, product: &IndexedProduct, z: u32, x: u32, y: u32) -> Vec<u8> {
        match self.index.tile(product, z, x, y) {
            RenditionLookup::Ready(tile) => tile.jpeg,
            other => panic!("tile {z}/{x}/{y}: {other:?}"),
        }
    }

    /// Waits until the eager work of every offered product is done, so the cache is at rest.
    fn settle(&self, previews: u64) {
        wait("the previews are made", || {
            self.index.rendition_status().previews >= previews
        });
    }

    fn stop(self) -> (Option<tempfile::TempDir>, PathBuf) {
        assert!(self.index.shutdown());
        let _ = self.store.shutdown(Duration::from_secs(5));
        let _ = self.database.shutdown(Duration::from_secs(5));
        let _ = self.threads.shutdown(Duration::from_secs(5));
        (self.dir, self.data)
    }
}

#[test]
fn every_image_gets_a_preview_after_it_is_indexed_and_the_original_is_only_read() {
    let station = Station::new();
    assert_eq!(station.index.rendition_status().workers, 2);
    let large = station.offer(product("large.png", 0, gradient(200, 120)));
    let small = station.offer(product("small.png", 1, gradient(40, 30)));
    let originals = files_of(&station.data.join("products"));
    // Nobody asked for the previews: they were queued when the products were indexed.
    station.settle(2);
    let cache_dir = station.cache();
    let path = cache::preview_path(&cache_dir, &large.entry.id, PREVIEW_SIDE, 85).unwrap();
    let on_disk = cache::read(&path).unwrap();
    // The longest side is the setting and the proportion is kept: 120 * 64 / 200 = 38.4.
    assert_eq!(frame_of(&on_disk), (64, 38, 1));
    assert_eq!(station.preview(&large), on_disk);
    // The history of the product records the thumbnail and the preview (task 093), once each, after
    // what came before (the two workers run in either order).
    let history =
        || swr_storage::history::list_blocking(&station.database, &large.entry.id, 100).unwrap();
    wait("the renditions are in the history", || {
        history()
            .iter()
            .filter(|e| e.kind == "rendition_created")
            .count()
            == 2
    });
    let entries = history();
    let kinds: Vec<&str> = entries.iter().map(|e| e.kind.as_str()).collect();
    // The reception comes first; a worker can finish before the entry of the index row is queued.
    assert_eq!(kinds[..2], ["received", "stored"]);
    let mut sorted = kinds.clone();
    sorted.sort_unstable();
    assert_eq!(
        sorted,
        [
            "indexed",
            "received",
            "rendition_created",
            "rendition_created",
            "stored"
        ]
    );
    let mut made: Vec<String> = entries
        .iter()
        .filter(|e| e.kind == "rendition_created")
        .map(|e| {
            let detail: serde_json::Value = serde_json::from_str(&e.detail).unwrap();
            detail["kind"].as_str().unwrap().to_owned()
        })
        .collect();
    made.sort();
    assert_eq!(made, ["preview", "thumbnail"]);
    // An image that is not larger than the setting has a preview of its own size.
    assert_eq!(frame_of(&station.preview(&small)), (40, 30, 1));
    // The preview is what the pixel pipeline gives for the original: decoded to 8 bits, reduced
    // by area average, encoded at the quality setting.
    let image = decode::decode(gradient(200, 120)).unwrap();
    let reduced = downscale::resize(&image, 64, 38);
    assert_eq!(on_disk, encode::jpeg(&reduced.pixels, 64, 38, 85).unwrap());
    // A product that is not an image has none, and nothing is invented for it.
    let weather = station.offer(text("w.txt", 2));
    assert_eq!(weather.entry.media, Media::Other);
    assert_eq!(station.index.preview(&weather), RenditionLookup::NotAnImage);
    assert_eq!(
        station.index.tiles_manifest(&weather),
        RenditionLookup::NotAnImage
    );
    assert_eq!(
        station.index.tile(&weather, 0, 0, 0),
        RenditionLookup::NotAnImage
    );
    // An image whose file is not a PNG has no preview: unavailable, with the failure reported.
    let broken = station.offer(product("broken.png", 3, b"not a png at all".to_vec()));
    wait("the preview failure is remembered", || {
        matches!(
            station.index.preview(&broken),
            RenditionLookup::Unavailable(_)
        )
    });
    let mut reported = false;
    while let Some(delivery) = station.events.try_recv() {
        reported |= matches!(
            &delivery.event,
            IndexEvent::RenditionFailed { id, kind: "preview", .. } if *id == broken.entry.id
        );
    }
    assert!(reported, "the failure is published for the log");
    assert_eq!(
        files_of(&station.data.join("products")),
        originals_with(&station, &originals)
    );
    station.stop();
}

/// The originals seen before plus the products offered since: nothing that was there changed.
fn originals_with(
    station: &Station,
    before: &BTreeMap<String, Vec<u8>>,
) -> BTreeMap<String, Vec<u8>> {
    let now = files_of(&station.data.join("products"));
    for (name, bytes) in before {
        assert_eq!(now.get(name), Some(bytes), "{name} changed");
    }
    now
}

#[test]
fn tiles_are_built_on_the_first_request_and_reused() {
    let station = Station::new();
    let large = station.offer(product("large.png", 0, gradient(200, 120)));
    let small = station.offer(product("small.png", 1, gradient(40, 30)));
    station.settle(2);
    let originals = files_of(&station.data.join("products"));
    let tiles_dir = cache::tiles_directory(&station.cache(), &large.entry.id).unwrap();
    assert!(!tiles_dir.exists(), "no pyramid before anybody asks");
    assert_eq!(station.index.rendition_status().pyramids, 0);
    // The first request of a tile, whatever its numbers, finds nothing ready and queues the build.
    assert_eq!(
        station.index.tile(&large, 99, 99, 99),
        RenditionLookup::Pending
    );
    let manifest = station.manifest(&large);
    // 200 x 120 in tiles of 32: 200, 100, 50, 25 -> four levels.
    assert_eq!(
        manifest,
        Manifest {
            width: 200,
            height: 120,
            tile_size: 32,
            levels: 4,
            quality: 85,
            alpha: false,
            source_checksum: large.checksum.clone(),
        }
    );
    assert_eq!(
        pyramid::manifest(&station.cache(), &large.entry.id),
        Some(manifest.clone())
    );
    let geometry = manifest.geometry();
    assert_eq!(geometry.tiles(3), Some((7, 4)));
    assert_eq!(geometry.tiles(0), Some((1, 1)));
    // Every tile of every level is there, at its size; edge tiles are smaller.
    for z in 0..geometry.levels {
        let (columns, rows) = geometry.tiles(z).unwrap();
        for y in 0..rows {
            for x in 0..columns {
                let (width, height, components) = frame_of(&station.tile(&large, z, x, y));
                assert_eq!(Some((width, height)), geometry.tile_size_at(z, x, y));
                assert_eq!(components, 1);
            }
        }
    }
    assert_eq!(frame_of(&station.tile(&large, 3, 6, 3)), (8, 24, 1));
    assert_eq!(frame_of(&station.tile(&large, 0, 0, 0)), (25, 15, 1));
    // Level 0 is the whole image reduced by halving, level by level.
    let mut level = decode::decode(gradient(200, 120)).unwrap();
    for _ in 0..3 {
        level = downscale::halve(&level);
    }
    assert_eq!(
        station.tile(&large, 0, 0, 0),
        encode::jpeg(&level.pixels, 25, 15, 85).unwrap()
    );
    // A tile outside the pyramid is refused, never invented.
    for (z, x, y) in [(4, 0, 0), (3, 7, 0), (3, 0, 4), (0, 1, 0), (u32::MAX, 0, 0)] {
        assert_eq!(
            station.index.tile(&large, z, x, y),
            RenditionLookup::OutOfRange,
            "{z}/{x}/{y}"
        );
    }
    // The pyramid is reused: more requests build nothing.
    assert_eq!(station.index.rendition_status().pyramids, 1);
    assert_eq!(
        station.index.tiles_manifest(&large),
        RenditionLookup::Ready(manifest)
    );
    assert_eq!(station.index.rendition_status().pyramids, 1);
    // An image that fits in its preview has no tiles.
    assert_eq!(
        station.index.tiles_manifest(&small),
        RenditionLookup::Unavailable(NOT_LARGER_THAN_PREVIEW)
    );
    assert_eq!(
        station.index.tile(&small, 0, 0, 0),
        RenditionLookup::Unavailable(NOT_LARGER_THAN_PREVIEW)
    );
    assert_eq!(files_of(&station.data.join("products")), originals);
    station.stop();
}

#[test]
fn renditions_are_rebuilt_identically_after_the_cache_is_deleted_and_follow_the_settings() {
    let station = Station::new();
    let large = station.offer(product("large.png", 0, gradient(200, 120)));
    station.settle(1);
    let preview = station.preview(&large);
    let manifest = station.manifest(&large);
    let before = files_of(&station.cache().join("renditions"));
    assert_eq!(
        before.len() as u64,
        // The preview, the card's picture and the manifest.
        1 + 1 + 1 + manifest.geometry().tile_count()
    );
    // The cache is regenerable: deleting it loses nothing.
    std::fs::remove_dir_all(station.cache()).unwrap();
    assert_eq!(station.index.preview(&large), RenditionLookup::Pending);
    assert_eq!(
        station.index.tiles_manifest(&large),
        RenditionLookup::Pending
    );
    assert_eq!(station.preview(&large), preview);
    assert_eq!(station.manifest(&large), manifest);
    assert_eq!(files_of(&station.cache().join("renditions")), before);
    // A lost tile makes the pyramid incomplete: it is built again, never answered half.
    std::fs::remove_file(cache::tile_path(&station.cache(), &large.entry.id, 3, 2, 1).unwrap())
        .unwrap();
    assert_eq!(
        station.index.tile(&large, 3, 2, 1),
        RenditionLookup::Pending
    );
    station.manifest(&large);
    assert_eq!(files_of(&station.cache().join("renditions")), before);
    // A new quality setting is another preview and another pyramid; nothing made with the
    // previous setting is served under the new one.
    station.quality.store(60, Ordering::Relaxed);
    assert_eq!(station.index.preview(&large), RenditionLookup::Pending);
    assert_eq!(
        station.index.tiles_manifest(&large),
        RenditionLookup::Pending
    );
    let other = station.preview(&large);
    assert_ne!(other, preview);
    assert_eq!(frame_of(&other), (64, 38, 1));
    assert_eq!(station.manifest(&large).quality, 60);
    assert_ne!(
        station.tile(&large, 0, 0, 0),
        before[&format!(
            "{}/{}/tiles/0/0_0.jpg",
            &large.entry.id[..2],
            large.entry.id
        )]
    );
    station.stop();
}

#[test]
fn the_sweep_deletes_only_the_tiles_nobody_asked_for_and_they_are_rebuilt_on_request() {
    let station = Station::new();
    let old = station.offer(product("old.png", 0, gradient(200, 120)));
    let recent = station.offer(product("recent.png", 1, gradient(180, 140)));
    station.settle(2);
    let old_manifest = station.manifest(&old);
    station.manifest(&recent);
    let thumbnail = |station: &Station, product: &IndexedProduct| {
        let mut found = None;
        wait("the thumbnail is made", || {
            if let ThumbnailLookup::Ready { png, .. } = station.index.thumbnail(product) {
                found = Some(png);
            }
            found.is_some()
        });
        found.unwrap()
    };
    let old_thumbnail = thumbnail(&station, &old);
    let old_preview = station.preview(&old);
    let now = SystemTime::now();
    // Within the keep time nothing is deleted.
    let report = station.index.sweep_tiles(now + 6 * DAY).unwrap();
    assert_eq!((report.examined, report.deleted), (0, 0));
    // The requests were written to the database by the sweep.
    for product in [&old, &recent] {
        let recorded =
            swr_storage::renditions::last_access_blocking(&station.database, &product.entry.id)
                .unwrap()
                .unwrap();
        assert!(recorded <= SystemTime::now() && recorded + DAY > now);
    }
    // The application is started again ten days later; meanwhile only `recent` was asked for,
    // one day ago.
    let (dir, data) = station.stop();
    let station = Station::open(dir, data);
    let later = now + 10 * DAY;
    swr_storage::renditions::touch_blocking(
        &station.database,
        &[(recent.entry.id.clone(), later - DAY)],
    )
    .unwrap();
    let report = station.index.sweep_tiles(later).unwrap();
    assert_eq!((report.examined, report.deleted, report.failed), (1, 1, 0));
    assert_eq!(station.index.rendition_status().swept, 1);
    let cache_dir = station.cache();
    // Only the tiles of `old` went: its preview and its thumbnail stay, and `recent` is whole.
    assert!(
        !cache::tiles_directory(&cache_dir, &old.entry.id)
            .unwrap()
            .exists()
    );
    assert!(pyramid::manifest(&cache_dir, &recent.entry.id).is_some());
    assert_eq!(station.preview(&old), old_preview);
    assert_eq!(thumbnail(&station, &old), old_thumbnail);
    assert_eq!(
        swr_storage::renditions::last_access_blocking(&station.database, &old.entry.id).unwrap(),
        None
    );
    // A second sweep finds nothing more.
    assert_eq!(station.index.sweep_tiles(later).unwrap().deleted, 0);
    // The next request builds the pyramid again, the same as before.
    assert_eq!(station.index.tiles_manifest(&old), RenditionLookup::Pending);
    assert_eq!(station.manifest(&old), old_manifest);
    station.stop();
}

#[test]
fn the_renditions_of_a_removed_product_are_removed_with_it() {
    let station = Station::new();
    let gone = station.offer(product("gone.png", 0, gradient(200, 120)));
    let kept = station.offer(product("kept.png", 1, gradient(180, 140)));
    station.settle(2);
    station.manifest(&gone);
    station.manifest(&kept);
    let cache_dir = station.cache();
    let directory = cache::rendition_directory(&cache_dir, &gone.entry.id).unwrap();
    assert!(directory.join("tiles").join("manifest.json").is_file());
    let originals = files_of(&station.data.join("products"));
    station.removed.publish(ProductRemoved {
        id: gone.entry.id.clone(),
    });
    wait("the removal is handled", || {
        let mut removed = false;
        while let Some(delivery) = station.events.try_recv() {
            removed |=
                matches!(&delivery.event, IndexEvent::Removed { id } if *id == gone.entry.id);
        }
        removed
    });
    assert!(
        !directory.exists(),
        "the preview and the tiles of the removed product are gone"
    );
    // The other product keeps everything, and no original was touched by the index.
    assert!(pyramid::manifest(&cache_dir, &kept.entry.id).is_some());
    assert!(
        cache::read(&cache::preview_path(&cache_dir, &kept.entry.id, PREVIEW_SIDE, 85).unwrap())
            .is_some()
    );
    assert_eq!(files_of(&station.data.join("products")), originals);
    station.stop();
}

/// The measurement the module document records: decoding, the preview and the tile pyramid of a
/// real image, with the time of each step. Run it alone and read the peak memory of the process:
/// `SWR_RENDITION_IMAGE=<png> cargo test -p swr-image --release --test renditions -- --ignored
/// --nocapture measure`.
#[test]
#[ignore = "a measurement on a real image named by SWR_RENDITION_IMAGE"]
fn measure_the_renditions_of_a_real_image() {
    let path = std::env::var("SWR_RENDITION_IMAGE").expect("SWR_RENDITION_IMAGE names a PNG");
    let dir = tempfile::tempdir().unwrap();
    let id = "0a".repeat(16);
    let settings = RenditionSettings::default();
    let file = std::fs::read(&path).unwrap();
    println!("original: {} octets", file.len());
    let started = Instant::now();
    let image = decode::decode(file).unwrap();
    println!(
        "decode: {} x {} in {:?}",
        image.width,
        image.height,
        started.elapsed()
    );
    let started = Instant::now();
    let side = settings.preview_max_side;
    let (width, height) = swr_image::thumbnail::thumbnail_size(image.width, image.height, side);
    let reduced = downscale::resize(&image, width, height);
    let preview = encode::jpeg(&reduced.pixels, width, height, settings.jpeg_quality).unwrap();
    println!(
        "preview: {width} x {height}, {} octets in {:?}",
        preview.len(),
        started.elapsed()
    );
    drop(reduced);
    let started = Instant::now();
    let manifest = pyramid::write(
        dir.path(),
        &id,
        image,
        settings.tile_size,
        settings.jpeg_quality,
        "measurement",
        &|| false,
    )
    .unwrap();
    let files = files_of(dir.path());
    println!(
        "pyramid: {} levels, {} tiles, {} octets in {:?}",
        manifest.levels,
        manifest.geometry().tile_count(),
        files.values().map(Vec::len).sum::<usize>(),
        started.elapsed()
    );
}
