// SPDX-License-Identifier: GPL-3.0-or-later

//! Incomplete images (task 094) through the real product store, database and workers: the coverage
//! read from the stored record, the partial display rendition and the thumbnail that carry no
//! pixel of the missing lines, the original that is never modified, and the status flow of an
//! image in reception with its events. No real hardware is needed.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};

use swr_core::{EventBus, StandardState, Subscription, ThreadManager};
use swr_image::{
    ContentPlan, Coverage, ImageIndex, IndexEvent, RenditionLookup, RenditionSettings,
    ThumbnailLookup, Variant, WorkerOptions,
};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::index::{self, IndexQuery, IndexedProduct, ReceptionStatus};
use swr_storage::{Area, ProductRemoved, ProductStore, StoreOptions, StoredProduct};

const PATIENCE: Duration = Duration::from_secs(60);
/// 2023-11-14T22:13:20Z.
const BASE_TIME: u64 = 1_700_000_000;
const WIDTH: u32 = 16;
const HEIGHT: u32 = 32;
/// The value of every received pixel, and of the fill the producer put in the missing lines.
const RECEIVED: u8 = 180;
const FILL: u8 = 0;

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

/// An 8-bit grayscale PNG with `value(y)` in every pixel of line `y`.
fn png8(value: impl Fn(u32) -> u8) -> Vec<u8> {
    let mut raw = Vec::new();
    for y in 0..HEIGHT {
        raw.push(0);
        raw.extend(std::iter::repeat_n(value(y), WIDTH as usize));
    }
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        png.extend_from_slice(&u32::try_from(data.len()).unwrap().to_be_bytes());
        png.extend_from_slice(kind);
        png.extend_from_slice(data);
        png.extend_from_slice(&crc32(&[kind, data]).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&WIDTH.to_be_bytes());
    ihdr.extend_from_slice(&HEIGHT.to_be_bytes());
    ihdr.extend_from_slice(&[8, 0, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(
        b"IDAT",
        &miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6),
    );
    chunk(b"IEND", &[]);
    png
}

/// The lines 8 to 15 of the image were never received and carry the fill.
fn incomplete_png() -> Vec<u8> {
    png8(|y| if (8..16).contains(&y) { FILL } else { RECEIVED })
}

/// The samples of a PNG of this crate's writers: the colour type and the unfiltered scanlines
/// (every filter is `0` there), without the filter octets.
fn samples(png: &[u8]) -> (u8, u32, u32, Vec<Vec<u8>>) {
    let width = u32::from_be_bytes(png[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(png[20..24].try_into().unwrap());
    let colour = png[25];
    let mut data = Vec::new();
    let mut at = 8;
    while at + 8 <= png.len() {
        let length = u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
        if &png[at + 4..at + 8] == b"IDAT" {
            data.extend_from_slice(&png[at + 8..at + 8 + length]);
        }
        at += 12 + length;
    }
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib(&data).unwrap();
    let channels = if colour == 4 { 2 } else { 1 };
    let row = width as usize * channels + 1;
    let rows = raw
        .chunks_exact(row)
        .map(|line| {
            assert_eq!(line[0], 0, "the writers use filter 0");
            line[1..].to_vec()
        })
        .collect();
    (colour, width, height, rows)
}

fn product(name: &str, minute: u64, status: &str, extra: &str, bytes: Vec<u8>) -> StoredProduct {
    let time = UNIX_EPOCH + Duration::from_secs(BASE_TIME + minute * 60);
    let stamp = swr_storage::layout::utc_timestamp(time);
    StoredProduct {
        plugin: "goes-hrit".to_owned(),
        satellite: Some("goes-19".to_owned()),
        kind: "image-abi".to_owned(),
        name: name.to_owned(),
        bytes,
        record: format!(
            "format=swr-product-record/1\nproduct={name}\ntype=image-abi\nstatus={status}\n\
             image.satellite=GOES-19\nimage.channel=C13\nimage.region=Full Disk\n\
             image.time_utc={stamp}\nimage.format=png\nimage.columns={WIDTH}\nimage.lines={HEIGHT}\n\
             {extra}"
        ),
        received: time,
        product_time: Some(time),
        reception: Some("goes19-hrit".to_owned()),
    }
}

/// The record lines of a 4-segment image whose second and third segments were not received.
const TWO_SEGMENTS_MISSING: &str = "image.segments=4\nimage.segments_received=2\n\
    image.missing_segments=2,3\nimage.missing_lines=8-15\nimage.missing_line_count=8\n\
    image.closed=superseded\nreason=segments missing; filled\n";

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
                out.insert(
                    path.strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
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
    _dir: tempfile::TempDir,
    data: PathBuf,
    threads: ThreadManager,
    database: Database,
    store: ProductStore,
    _removed: EventBus<ProductRemoved>,
    index: ImageIndex,
    events: Subscription<IndexEvent>,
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
                renditions: Arc::new(|| RenditionSettings {
                    preview_max_side: 16,
                    tile_size: 16,
                    ..RenditionSettings::default()
                }),
                ..WorkerOptions::fixed(16)
            },
            &threads,
        )
        .unwrap();
        let events = index.events().subscribe(1_024);
        Self {
            _dir: dir,
            data,
            threads,
            database,
            store,
            _removed: removed,
            index,
            events,
        }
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
        let found = found.unwrap();
        // The row is written before the source headers: wait for them.
        wait("the source headers are stored", || {
            !swr_storage::metadata::list_blocking(&self.database, &found.entry.id)
                .unwrap()
                .is_empty()
        });
        found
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

    fn coverage(&self, product: &IndexedProduct) -> Coverage {
        let fields =
            swr_storage::metadata::list_blocking(&self.database, &product.entry.id).unwrap();
        Coverage::of(&product.entry, &fields)
    }

    fn partial(&self, product: &IndexedProduct, max_side: Option<u32>) -> Vec<u8> {
        let coverage = self.coverage(product);
        let plan = ContentPlan::of_covered(&product.entry, max_side, &coverage).unwrap();
        assert!(matches!(plan, ContentPlan::Partial { .. }), "{plan:?}");
        let mut found = None;
        wait("the partial rendition is made", || {
            if let RenditionLookup::Ready(content) = self.index.content(product, plan) {
                assert_eq!(content.variant, Variant::Partial);
                assert_eq!(content.content_type, "image/png");
                found = Some(content.bytes);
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

    fn expect(&self, what: &str, accept: impl Fn(&IndexEvent) -> bool) {
        wait(what, || {
            while let Some(delivery) = self.events.try_recv() {
                if accept(&delivery.event) {
                    return true;
                }
            }
            false
        });
    }

    fn stop(self) {
        assert!(self.index.shutdown());
        let _ = self.store.shutdown(Duration::from_secs(5));
        let _ = self.database.shutdown(Duration::from_secs(5));
        let _ = self.threads.shutdown(Duration::from_secs(5));
    }
}

#[test]
fn the_coverage_of_an_incomplete_reference_is_what_its_record_says() {
    let station = Station::new();
    let found = station.offer(product(
        "a.png",
        0,
        "incomplete",
        TWO_SEGMENTS_MISSING,
        incomplete_png(),
    ));
    let coverage = station.coverage(&found);
    assert!(coverage.known && coverage.regions_complete);
    assert_eq!(
        (coverage.segments_expected, coverage.segments_received),
        (Some(4), Some(2))
    );
    assert_eq!(coverage.missing_segments, [2, 3]);
    assert_eq!(coverage.missing_rows(), [(8, 15)]);
    assert_eq!(
        (coverage.missing_lines, coverage.width, coverage.height),
        (Some(8), Some(WIDTH), Some(HEIGHT))
    );
    // A product the record says nothing about is unknown, never complete; a complete one has no gap.
    let silent = station.offer(product("b.png", 1, "incomplete", "", incomplete_png()));
    let unknown = station.coverage(&silent);
    assert!(!unknown.known && !unknown.has_gaps() && unknown.segments_expected.is_none());
    assert!(!matches!(
        ContentPlan::of_covered(&silent.entry, None, &unknown),
        Some(ContentPlan::Partial { .. })
    ));
    let whole = station.offer(product(
        "c.png",
        2,
        "complete",
        "image.segments=4\nimage.segments_received=4\n",
        png8(|_| RECEIVED),
    ));
    let complete = station.coverage(&whole);
    assert!(complete.known && !complete.has_gaps());
    station.stop();
}

#[test]
fn the_partial_rendition_has_the_received_lines_of_the_original_and_nothing_else() {
    let station = Station::new();
    let found = station.offer(product(
        "a.png",
        0,
        "incomplete",
        TWO_SEGMENTS_MISSING,
        incomplete_png(),
    ));
    let root = station.data.join("products");
    let before = files_of(&root);

    let full = station.partial(&found, None);
    let (colour, width, height, rows) = samples(&full);
    assert_eq!(
        (colour, width, height),
        (4, WIDTH, HEIGHT),
        "grayscale with alpha, the size of the image"
    );
    for (y, row) in rows.iter().enumerate() {
        let missing = (8..16).contains(&y);
        for pixel in row.as_chunks::<2>().0 {
            if missing {
                assert_eq!(*pixel, [0, 0], "line {y}: no data and transparent");
            } else {
                assert_eq!(
                    *pixel,
                    [RECEIVED, 255],
                    "line {y}: the received value, opaque"
                );
            }
        }
    }

    // Reduced: the lines that are fully missing stay transparent; the fill never darkens a box.
    let reduced = station.partial(&found, Some(1024));
    assert_eq!(
        samples(&reduced).1,
        WIDTH,
        "an image that is not larger keeps its size"
    );

    // The thumbnail is made from the received data too.
    let (colour, width, height, rows) = samples(&station.thumbnail(&found));
    assert_eq!((colour, width, height), (4, 8, 16));
    for (y, row) in rows.iter().enumerate() {
        let expected: [u8; 2] = if (4..8).contains(&y) {
            [0, 0]
        } else {
            [RECEIVED, 255]
        };
        assert!(
            row.as_chunks::<2>().0.iter().all(|p| *p == expected),
            "thumbnail line {y}"
        );
    }

    // The original is only read.
    assert_eq!(files_of(&root), before);
    assert!(
        station
            .index
            .content(&found, ContentPlan::Original)
            .is_ready_or_pending()
    );
    station.stop();
}

#[test]
fn a_complete_image_has_a_plain_thumbnail_and_no_partial_rendition() {
    let station = Station::new();
    let found = station.offer(product("a.png", 0, "complete", "", png8(|_| RECEIVED)));
    let (colour, width, height, rows) = samples(&station.thumbnail(&found));
    assert_eq!(
        (colour, width, height),
        (0, 8, 16),
        "no alpha channel when nothing is missing"
    );
    assert!(rows.iter().all(|row| row.iter().all(|v| *v == RECEIVED)));
    let coverage = station.coverage(&found);
    assert!(!matches!(
        ContentPlan::of_covered(&found.entry, None, &coverage),
        Some(ContentPlan::Partial { .. })
    ));
    station.stop();
}

#[test]
fn an_image_in_reception_ends_complete_or_incomplete_with_an_event_and_fresh_renditions() {
    let station = Station::new();
    let found = station.offer(product(
        "a.png",
        0,
        "in-progress",
        TWO_SEGMENTS_MISSING,
        incomplete_png(),
    ));
    assert_eq!(found.entry.status, ReceptionStatus::InProgress);
    let id = found.entry.id.clone();
    // The thumbnail made while it was in progress is gone once its status is final: it is made again.
    let before = station.thumbnail(&found);
    let thumbnail_file = station
        .data
        .join("cache")
        .join("thumbnails")
        .join(&id[..2])
        .join(format!("{id}-16.png"));
    assert!(thumbnail_file.exists());
    std::fs::write(&thumbnail_file, b"stale").unwrap();

    assert!(
        station
            .index
            .change_status(&id, ReceptionStatus::Complete)
            .unwrap()
    );
    station.expect(
        "updated",
        |e| matches!(e, IndexEvent::Updated { id: u } if *u == id),
    );
    assert_eq!(station.all()[0].entry.status, ReceptionStatus::Complete);
    let after = station.thumbnail(&station.all()[0]);
    assert_eq!(
        after, before,
        "regenerated from the file, not the stale cache"
    );

    assert!(
        station
            .index
            .change_status(&id, ReceptionStatus::Incomplete)
            .unwrap()
    );
    station.expect(
        "updated again",
        |e| matches!(e, IndexEvent::Updated { id: u } if *u == id),
    );
    assert_eq!(station.all()[0].entry.status, ReceptionStatus::Incomplete);
    // The same status again is not a change and publishes nothing new.
    assert!(
        station
            .index
            .change_status(&id, ReceptionStatus::Incomplete)
            .unwrap()
    );
    station.stop();
}

trait LookupExt {
    fn is_ready_or_pending(&self) -> bool;
}

impl<T> LookupExt for RenditionLookup<T> {
    fn is_ready_or_pending(&self) -> bool {
        matches!(self, RenditionLookup::Ready(_) | RenditionLookup::Pending)
    }
}
