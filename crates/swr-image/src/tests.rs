// SPDX-License-Identifier: GPL-3.0-or-later

//! The image index (task 088): indexing on arrival from the real product store, the query
//! contract, removal, status transitions and the re-indexing from the files (rebuild, unparsable
//! and missing files, idempotence, cancellation, originals untouched).

#![allow(clippy::unwrap_used, clippy::panic)]
#![allow(clippy::too_many_lines)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant, UNIX_EPOCH};

use swr_core::{EventBus, StandardState, Subscription, ThreadManager};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::files::{self, FileReference};
use swr_storage::index::{
    self, IndexEntry, IndexQuery, IndexedProduct, Media, ReceptionStatus, Selector, SortKey, Upsert,
};
use swr_storage::{Area, ProductRemoved, ProductStore, StoreOptions, StoredProduct};

use crate::reindex::ReindexState;
use crate::{ImageIndex, IndexEvent, ThumbnailLookup};

mod animation;
mod animation_mark;
mod annotate;
mod auto_products;
mod colour;
mod compose;
mod compose_work;
mod composite;
mod edit_recipe;
mod enhance;
mod inherited;
mod marking;
mod metadata_history;
mod navigation;
mod overlay;
mod pixel;
mod processing;
mod watermark;

/// 2023-11-14T22:13:20Z.
const BASE_TIME: u64 = 1_700_000_000;
/// The deadline that bounds a hang of a `wait`: every wait is on a condition and returns when it
/// holds, so this is never what makes a test pass. A saturated machine runs the animation work of
/// a whole library run at a lowered priority, which took up to a minute for one test (task 402).
const PATIENCE: Duration = Duration::from_secs(240);
/// The environment variable that lowers the hang bound for a mutation check (task 434): a test that
/// fails by a broken behaviour then reports in seconds instead of waiting for [`PATIENCE`]. Unset,
/// the bound is [`PATIENCE`], so a loaded run keeps a bound no run reaches.
const HANG_BOUND_ENV: &str = "SWR_TEST_HANG_BOUND_SECS";

/// The hang bound of the waits and of the shutdown of the tests: [`PATIENCE`], or the seconds in
/// `SWR_TEST_HANG_BOUND_SECS` when that is set to a positive number.
fn hang_bound() -> Duration {
    std::env::var(HANG_BOUND_ENV)
        .ok()
        .and_then(|text| text.trim().parse::<u64>().ok())
        .filter(|seconds| *seconds > 0)
        .map_or(PATIENCE, Duration::from_secs)
}
/// The thumbnail size of the tests.
const THUMBNAIL_SIZE: u32 = 16;

struct Station {
    dir: tempfile::TempDir,
    root: PathBuf,
    threads: ThreadManager,
    database: Database,
    store: ProductStore,
    removed: EventBus<ProductRemoved>,
    index: ImageIndex,
    events: Subscription<IndexEvent>,
    size: Arc<AtomicU32>,
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
}

fn wait(what: &str, done: impl FnMut() -> bool) {
    wait_within(hang_bound(), what, done);
}

/// [`wait`] with the hang bound a test chooses.
fn wait_within(bound: Duration, what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + bound;
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn station() -> Station {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = Database::open_config(
        &swr_config::Database::default(),
        dir.path(),
        DatabaseOptions::default(),
        &threads,
        EventBus::new(),
    );
    assert_eq!(database.state(), StandardState::Running);
    let root = dir.path().join("products");
    let options = StoreOptions {
        database: Some(database.clone()),
        ..StoreOptions::new(64)
    };
    let store = ProductStore::start_at(root.clone(), options, &threads).unwrap();
    let removed = EventBus::new();
    let directory = root.clone();
    let cache = dir.path().join("cache");
    let derived = dir.path().join("derived");
    let size = Arc::new(AtomicU32::new(THUMBNAIL_SIZE));
    let index_size = Arc::clone(&size);
    let index = ImageIndex::start(
        database.clone(),
        Arc::new(move |area| match area {
            Area::Cache => cache.clone(),
            Area::Derived => derived.clone(),
            Area::Products => directory.clone(),
        }),
        &store.stored_events(),
        &removed,
        64,
        crate::WorkerOptions {
            thumbnail_size: Arc::new(move || index_size.load(Ordering::Relaxed)),
            ..crate::WorkerOptions::fixed(THUMBNAIL_SIZE)
        },
        &threads,
    )
    .unwrap();
    let events = index.events().subscribe(1_024);
    Station {
        dir,
        root,
        threads,
        database,
        store,
        removed,
        index,
        events,
        size,
    }
}

impl Station {
    fn offer(&self, product: StoredProduct) {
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
    }

    fn expect(&self, what: &str, mut accept: impl FnMut(&IndexEvent) -> bool) {
        wait(what, || {
            while let Some(delivery) = self.events.try_recv() {
                if accept(&delivery.event) {
                    return true;
                }
            }
            false
        });
    }

    fn all(&self) -> Vec<IndexedProduct> {
        let query = IndexQuery {
            limit: 200,
            ..IndexQuery::default()
        };
        runtime()
            .block_on(index::list(&self.database, &query))
            .unwrap()
            .items
    }

    fn reindex_and_wait(&self) -> crate::reindex::ReindexReport {
        self.index.reindex().unwrap();
        wait("the re-indexing ends", || {
            self.index.reindex_report().is_some_and(|r| {
                !matches!(r.state, ReindexState::Running | ReindexState::Cancelling)
            })
        });
        self.index.reindex_report().unwrap()
    }

    fn stop(self) {
        assert!(self.index.shutdown_within(hang_bound()));
        let _ = self.store.shutdown(Duration::from_secs(5));
        let _ = self.database.shutdown(Duration::from_secs(5));
        let _ = self.threads.shutdown(Duration::from_secs(5));
    }
}

fn png(width: u32, height: u32, depth: u8) -> Vec<u8> {
    let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
    bytes.extend_from_slice(b"IHDR");
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes.push(depth);
    bytes.extend_from_slice(&[0; 40]);
    bytes
}

fn image_record(channel: &str, region: &str, status: &str, time: &str) -> String {
    format!(
        "format=swr-product-record/1\nproduct=x.png\ntype=image-abi\nstatus={status}\n\
         image.satellite=GOES-19\nimage.channel={channel}\nimage.region={region}\n\
         image.time_utc={time}\nimage.format=png\nimage.columns=8\nimage.lines=8\n"
    )
}

fn image(name: &str, minute: u64, channel: &str, region: &str, status: &str) -> StoredProduct {
    let time = BASE_TIME + minute * 60;
    let stamp = swr_storage::layout::utc_timestamp(UNIX_EPOCH + Duration::from_secs(time));
    StoredProduct {
        plugin: "goes-hrit".to_owned(),
        satellite: Some("goes-19".to_owned()),
        kind: "image-abi".to_owned(),
        name: name.to_owned(),
        bytes: png(8, 8, 8),
        record: image_record(channel, region, status, &stamp),
        received: UNIX_EPOCH + Duration::from_secs(time + 30),
        product_time: Some(UNIX_EPOCH + Duration::from_secs(time)),
        reception: Some("goes19-hrit".to_owned()),
    }
}

fn text(name: &str, minute: u64) -> StoredProduct {
    StoredProduct {
        plugin: "goes-hrit".to_owned(),
        satellite: Some("goes-19".to_owned()),
        kind: "emwin-text".to_owned(),
        name: name.to_owned(),
        bytes: b"WEATHER".to_vec(),
        record: format!("format=swr-product-record/1\nproduct={name}\nstatus=complete\n"),
        received: UNIX_EPOCH + Duration::from_secs(BASE_TIME + minute * 60),
        product_time: None,
        reception: None,
    }
}

fn files_of(root: &Path) -> BTreeMap<String, String> {
    fn walk(dir: &Path, root: &Path, out: &mut BTreeMap<String, String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, root, out);
            } else {
                let relative = path.strip_prefix(root).unwrap();
                out.insert(
                    relative.to_string_lossy().replace('\\', "/"),
                    files::checksum_of_file(&path).unwrap(),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

/// A row without the time it was written, to compare two indexes.
fn comparable(rows: &[IndexedProduct]) -> Vec<(IndexEntry, String)> {
    let mut rows: Vec<_> = rows
        .iter()
        .map(|p| {
            let mut entry = p.entry.clone();
            entry.indexed_at = UNIX_EPOCH;
            (entry, p.path.clone())
        })
        .collect();
    rows.sort_by(|a, b| a.1.cmp(&b.1));
    rows
}

#[test]
fn a_stored_product_is_indexed_once_with_its_attributes_and_an_event() {
    let station = station();
    station.offer(image("a.png", 0, "C13", "Full Disk", "complete"));
    station.expect("the product is indexed", |e| {
        matches!(e, IndexEvent::Indexed { .. })
    });
    let rows = station.all();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.entry.satellite.as_deref(), Some("goes-19"));
    assert_eq!(row.entry.channel.as_deref(), Some("C13"));
    assert_eq!(row.entry.region.as_deref(), Some("Full Disk"));
    assert_eq!(row.entry.product_type, "image-abi");
    assert_eq!(row.entry.format.as_deref(), Some("png"));
    assert_eq!(row.entry.status, ReceptionStatus::Complete);
    assert_eq!(row.entry.media, Media::Image);
    assert_eq!(
        row.entry.product_time,
        UNIX_EPOCH + Duration::from_secs(BASE_TIME)
    );
    assert!(!row.entry.time_from_reception);
    assert_eq!(
        (row.entry.width, row.entry.height, row.entry.bit_depth),
        (Some(8), Some(8), Some(8))
    );
    assert_eq!(row.entry.reception.as_deref(), Some("goes19-hrit"));
    // The same product again is a duplicate of the store: no second event, no second row.
    station.offer(image("a.png", 0, "C13", "Full Disk", "complete"));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(station.all().len(), 1);
    assert_eq!(station.index.status().indexed, 1);
    // A product with nothing but its type: the rest is unknown, never guessed.
    station.offer(text("w.txt", 1));
    station.expect("the text is indexed", |e| {
        matches!(e, IndexEvent::Indexed { .. })
    });
    let text_row = station
        .all()
        .into_iter()
        .find(|p| p.entry.media == Media::Other)
        .unwrap();
    assert_eq!(text_row.entry.channel, None);
    assert_eq!(text_row.entry.region, None);
    assert_eq!(text_row.entry.format.as_deref(), Some("txt"));
    assert!(text_row.entry.time_from_reception);
    assert_eq!(station.index.state(), StandardState::Available);
    station.stop();
}

/// An image of `own` satellite received while the reception profile is GOES-19 (the stored file
/// and its reference say `goes-19`, the record says whose image it is).
fn relayed_image(name: &str, minute: u64, own: &str) -> StoredProduct {
    let mut product = image(name, minute, "C13", "Full Disk", "complete");
    product.record = product
        .record
        .replace("image.satellite=GOES-19", &format!("image.satellite={own}"));
    product
}

/// Task 344: a relayed Himawari image is listed under its own satellite with the band name of its
/// agency, and an image of an origin nobody identified is listed under no satellite, never under the one
/// received.
#[test]
fn a_himawari_relay_is_listed_under_himawari_and_an_unidentified_one_under_no_satellite() {
    let station = station();
    let mut himawari = image("himawari.png", 0, "IR1", "FD", "complete");
    himawari.record = himawari
        .record
        .replace("image.satellite=GOES-19", "image.satellite=HIMAWARI-9");
    let mut unnamed = image("unnamed.png", 10, "C13", "FD", "complete");
    unnamed.record = unnamed
        .record
        .replace("image.satellite=GOES-19", "image.origin=not-identified");
    for product in [himawari, unnamed] {
        station.offer(product);
        station.expect("the product is indexed", |e| {
            matches!(e, IndexEvent::Indexed { .. })
        });
    }
    let rt = runtime();
    let all = rt
        .block_on(index::list(&station.database, &IndexQuery::default()))
        .unwrap()
        .items;
    let mut listed: Vec<_> = all
        .iter()
        .map(|p| (p.entry.satellite.as_deref(), p.entry.channel.as_deref()))
        .collect();
    listed.sort_unstable();
    assert_eq!(
        listed,
        [(None, Some("C13")), (Some("himawari-9"), Some("IR1"))]
    );
    assert!(
        all.iter()
            .all(|p| p.reception_satellite.as_deref() == Some("goes-19"))
    );
    let facets = rt
        .block_on(index::facets(&station.database, &IndexQuery::default()))
        .unwrap();
    let values: Vec<_> = facets
        .satellite
        .values
        .iter()
        .map(|v| (v.value.as_str(), v.count))
        .collect();
    assert_eq!(values, [("himawari-9", 1)]);
    station.stop();
}

/// Task 243: the GOES-19 broadcast relays the imagery of other satellites (GOES-18 full disks, whose
/// NOAA `product_id` is 18). The index took the satellite of the reception profile before the
/// satellite of the image, so a relayed GOES-18 file was stored and listed as GOES-19: the
/// satellite filter never offered GOES-18. Synthetic products: the stored files are one-pixel-sized
/// stand-ins; the reception profile is the one a GOES-19 station would write.
#[test]
fn a_relayed_image_is_listed_under_its_own_satellite_and_says_who_relayed_it() {
    let station = station();
    for (name, minute, own) in [("own.png", 0, "GOES-19"), ("relayed.png", 10, "GOES-18")] {
        station.offer(relayed_image(name, minute, own));
        station.expect("the product is indexed", |e| {
            matches!(e, IndexEvent::Indexed { .. })
        });
    }
    let rt = runtime();
    let by = |satellite: &str| {
        let query = IndexQuery {
            satellite: vec![satellite.to_owned()],
            limit: 50,
            ..IndexQuery::default()
        };
        rt.block_on(index::list(&station.database, &query))
            .unwrap()
            .items
    };
    let eighteen = by("goes-18");
    assert_eq!(eighteen.len(), 1, "the relayed image is under GOES-18");
    let relayed = &eighteen[0];
    assert_eq!(relayed.entry.satellite.as_deref(), Some("goes-18"));
    assert_eq!(
        relayed.reception_satellite.as_deref(),
        Some("goes-19"),
        "the product says it came through the GOES-19 reception"
    );
    assert!(
        relayed.path.starts_with("goes-19/"),
        "the file stays where the reception stored it: {}",
        relayed.path
    );
    let nineteen = by("goes-19");
    assert_eq!(
        nineteen.len(),
        1,
        "the GOES-19 filter no longer holds the relayed image"
    );
    assert_eq!(nineteen[0].entry.satellite.as_deref(), Some("goes-19"));
    assert_eq!(nineteen[0].reception_satellite.as_deref(), Some("goes-19"));
    // The gallery facet offers both satellites.
    let facets = rt
        .block_on(index::facets(&station.database, &IndexQuery::default()))
        .unwrap();
    let values: Vec<(&str, u64)> = facets
        .satellite
        .values
        .iter()
        .map(|v| (v.value.as_str(), v.count))
        .collect();
    assert_eq!(values.len(), 2, "{values:?}");
    assert!(
        values.contains(&("goes-18", 1)) && values.contains(&("goes-19", 1)),
        "{values:?}"
    );
    // The latest-per-product view of a satellite reads the same attribute.
    let latest = rt
        .block_on(index::latest_per_product(&station.database, "goes-18"))
        .unwrap();
    assert_eq!(latest.len(), 1);
    assert_eq!(latest[0].id, relayed.entry.id);

    // A row indexed before the fix holds the receiving satellite for the relayed image; a
    // re-indexing from the files corrects it.
    let mut stale = relayed.entry.clone();
    stale.satellite = Some("goes-19".to_owned());
    index::upsert_blocking(&station.database, &stale).unwrap();
    assert_eq!(by("goes-18").len(), 0);
    let report = station.reindex_and_wait();
    assert_eq!(report.state, ReindexState::Finished, "{report:?}");
    assert_eq!(report.updated, 1, "{report:?}");
    assert_eq!(by("goes-18").len(), 1);
    assert_eq!(by("goes-18")[0].entry.id, relayed.entry.id);
    station.stop();
}

/// Rows with known attributes, written straight into the index.
fn populate(station: &Station) {
    let rows = [
        (
            "a",
            "goes-18",
            "C02",
            "Full Disk",
            "png",
            "image-abi",
            ReceptionStatus::Complete,
            0,
        ),
        (
            "b",
            "goes-19",
            "C02",
            "Mesoscale 1",
            "png",
            "image-abi",
            ReceptionStatus::Incomplete,
            10,
        ),
        (
            "c",
            "goes-19",
            "C13",
            "Full Disk",
            "png",
            "image-abi",
            ReceptionStatus::Complete,
            20,
        ),
        (
            "d",
            "goes-19",
            "C13",
            "Full Disk",
            "jpg",
            "image-other",
            ReceptionStatus::Complete,
            30,
        ),
        (
            "e",
            "goes-19",
            "C13",
            "Mesoscale 2",
            "png",
            "image-abi",
            ReceptionStatus::InProgress,
            40,
        ),
    ];
    for (name, satellite, channel, region, format, kind, status, minute) in rows {
        let time = UNIX_EPOCH + Duration::from_secs(BASE_TIME + minute * 60);
        let reference = FileReference {
            area: Area::Products,
            path: format!("{satellite}/2023/11/14/{kind}/{name}.{format}"),
            size: 1,
            checksum: "00".repeat(32),
            layout_version: 1,
            satellite: Some(satellite.to_owned()),
            plugin: "p".to_owned(),
            product_type: kind.to_owned(),
            product_time: time,
            time_from_reception: false,
            stored_at: time,
            reception: None,
            parent_id: None,
        };
        files::record_blocking(&station.database, &reference).unwrap();
        let entry = IndexEntry {
            id: reference.id(),
            satellite: Some(satellite.to_owned()),
            channel: Some(channel.to_owned()),
            region: Some(region.to_owned()),
            product_type: kind.to_owned(),
            format: Some(format.to_owned()),
            status,
            media: Media::Image,
            product_time: time,
            time_from_reception: false,
            width: None,
            height: None,
            bit_depth: None,
            reception: None,
            indexed_at: time,
            rule: None,
            title: None,
        };
        assert_eq!(
            index::upsert_blocking(&station.database, &entry).unwrap(),
            Upsert::Inserted
        );
    }
}

fn names(page: &swr_storage::index::IndexPage) -> String {
    page.items
        .iter()
        .map(|p| {
            p.path
                .rsplit('/')
                .next()
                .unwrap()
                .split('.')
                .next()
                .unwrap()
                .to_owned()
        })
        .collect::<String>()
}

#[test]
fn the_query_filters_by_each_criterion_alone_and_combined_sorts_and_pages() {
    let station = station();
    populate(&station);
    let rt = runtime();
    let run = |q: IndexQuery| rt.block_on(index::list(&station.database, &q)).unwrap();
    let base = IndexQuery::default();
    // Newest first by default.
    assert_eq!(names(&run(base.clone())), "edcba");
    assert_eq!(run(base.clone()).total, 5);
    let at = |minute: u64| UNIX_EPOCH + Duration::from_secs(BASE_TIME + minute * 60);
    let cases: Vec<(&str, IndexQuery, &str)> = vec![
        (
            "satellite",
            IndexQuery {
                satellite: vec!["goes-18".into()],
                ..base.clone()
            },
            "a",
        ),
        (
            "channel",
            IndexQuery {
                channel: vec!["C13".into()],
                ..base.clone()
            },
            "edc",
        ),
        (
            "region",
            IndexQuery {
                region: vec!["Full Disk".into()],
                ..base.clone()
            },
            "dca",
        ),
        (
            "type",
            IndexQuery {
                product_type: vec!["image-other".into()],
                ..base.clone()
            },
            "d",
        ),
        (
            "format",
            IndexQuery {
                format: vec!["jpg".into()],
                ..base.clone()
            },
            "d",
        ),
        (
            "status",
            IndexQuery {
                status: vec![ReceptionStatus::Incomplete],
                ..base.clone()
            },
            "b",
        ),
        (
            "from",
            IndexQuery {
                from: Some(at(20)),
                ..base.clone()
            },
            "edc",
        ),
        (
            "to (exclusive)",
            IndexQuery {
                to: Some(at(20)),
                ..base.clone()
            },
            "ba",
        ),
        (
            "range",
            IndexQuery {
                from: Some(at(10)),
                to: Some(at(40)),
                ..base.clone()
            },
            "dcb",
        ),
        (
            "combined",
            IndexQuery {
                satellite: vec!["goes-19".into()],
                channel: vec!["C13".into()],
                status: vec![ReceptionStatus::Complete],
                ..base.clone()
            },
            "dc",
        ),
        (
            "nothing",
            IndexQuery {
                channel: vec!["C99".into()],
                ..base.clone()
            },
            "",
        ),
        (
            "media",
            IndexQuery {
                media: Some(Media::Other),
                ..base.clone()
            },
            "",
        ),
        // Task 274: a selection holds the products matching any selector.
        (
            "selection",
            IndexQuery {
                selection: vec![
                    Selector {
                        channel: Some("C02".into()),
                        ..Selector::default()
                    },
                    Selector {
                        channel: Some("C13".into()),
                        not_types: vec!["image-other".into()],
                        ..Selector::default()
                    },
                ],
                ..base.clone()
            },
            "ecba",
        ),
        (
            "selection and a filter",
            IndexQuery {
                selection: vec![Selector {
                    channel: Some("C13".into()),
                    ..Selector::default()
                }],
                region: vec!["Full Disk".into()],
                ..base.clone()
            },
            "dc",
        ),
        (
            "selection of a rule none of them has",
            IndexQuery {
                selection: vec![Selector {
                    rule: Some("false-colour-fc".into()),
                    ..Selector::default()
                }],
                ..base.clone()
            },
            "",
        ),
    ];
    for (what, query, expected) in cases {
        assert_eq!(names(&run(query)), expected, "{what}");
    }
    // Sorting: ascending time, and the other criteria (nulls last, then newest first).
    assert_eq!(
        names(&run(IndexQuery {
            descending: false,
            ..base.clone()
        })),
        "abcde"
    );
    for (key, descending, expected) in [
        (SortKey::Channel, false, "baedc"),
        (SortKey::Satellite, false, "aedcb"),
        (SortKey::Status, false, "dcaeb"),
        (SortKey::Format, true, "ecbad"),
    ] {
        assert_eq!(
            names(&run(IndexQuery {
                sort: key,
                descending,
                ..base.clone()
            })),
            expected,
            "{}",
            key.name()
        );
    }
    // Paging: bounded size, an offset past the end, the total over every page.
    let first = run(IndexQuery {
        limit: 2,
        ..base.clone()
    });
    let second = run(IndexQuery {
        limit: 2,
        offset: 2,
        ..base.clone()
    });
    let third = run(IndexQuery {
        limit: 2,
        offset: 4,
        ..base.clone()
    });
    assert_eq!(
        (names(&first), names(&second), names(&third)),
        ("ed".into(), "cb".into(), "a".into())
    );
    assert!(
        [first.total, second.total, third.total]
            .iter()
            .all(|t| *t == 5)
    );
    assert_eq!(
        run(IndexQuery {
            offset: 99,
            ..base.clone()
        })
        .items
        .len(),
        0
    );
    assert_eq!(
        run(IndexQuery {
            limit: 100_000,
            ..base.clone()
        })
        .items
        .len(),
        5
    );
    assert_eq!(
        run(IndexQuery { limit: 0, ..base }).items.len(),
        1,
        "a page has at least one row"
    );
    station.stop();
}

#[test]
fn a_status_change_updates_the_row_and_never_the_file() {
    let station = station();
    station.offer(image("a.png", 0, "C13", "Full Disk", "in-progress"));
    station.expect("indexed", |e| matches!(e, IndexEvent::Indexed { .. }));
    let before = files_of(&station.root);
    let id = station.all()[0].entry.id.clone();
    assert_eq!(station.all()[0].entry.status, ReceptionStatus::InProgress);
    assert!(index::set_status_blocking(&station.database, &id, ReceptionStatus::Complete).unwrap());
    assert_eq!(station.all()[0].entry.status, ReceptionStatus::Complete);
    assert!(
        index::set_status_blocking(&station.database, &id, ReceptionStatus::Incomplete).unwrap()
    );
    assert_eq!(station.all()[0].entry.status, ReceptionStatus::Incomplete);
    assert!(
        !index::set_status_blocking(
            &station.database,
            "0".repeat(32).as_str(),
            ReceptionStatus::Complete
        )
        .unwrap()
    );
    assert_eq!(files_of(&station.root), before);
    station.stop();
}

#[test]
fn a_removed_product_loses_its_row_and_nothing_else() {
    let station = station();
    station.offer(image("a.png", 0, "C13", "Full Disk", "complete"));
    station.expect("indexed", |e| matches!(e, IndexEvent::Indexed { .. }));
    let before = files_of(&station.root);
    let id = station.all()[0].entry.id.clone();
    station.removed.publish(ProductRemoved { id: id.clone() });
    station.expect(
        "removed",
        |e| matches!(e, IndexEvent::Removed { id: r } if *r == id),
    );
    assert_eq!(station.all().len(), 0);
    assert_eq!(files_of(&station.root), before, "no file is touched");
    // Task 171: the retention deletes the row with the reference; the notice still goes out.
    station.removed.publish(ProductRemoved { id: id.clone() });
    station.expect(
        "removed again",
        |e| matches!(e, IndexEvent::Removed { id: r } if *r == id),
    );
    station.stop();
}

/// A store of images, texts and a lone file, and the checksums of what is on disk.
fn fixture(station: &Station) -> BTreeMap<String, String> {
    for n in 0..4 {
        station.offer(image(
            &format!("i{n}.png"),
            n,
            "C13",
            "Full Disk",
            "complete",
        ));
    }
    station.offer(image("late.png", 9, "C02", "Mesoscale 1", "incomplete"));
    station.offer(text("w1.txt", 2));
    station.offer(text("w2.txt", 3));
    wait("everything is indexed", || {
        station.index.status().indexed == 7
    });
    // A file the layout holds that the store never referenced (an older layout): no record.
    let lone = station.root.join("goes-19/2023/11/14/lrit-other");
    std::fs::create_dir_all(&lone).unwrap();
    std::fs::write(lone.join("lone.bin"), b"abc").unwrap();
    files_of(&station.root)
}

/// Forgets every index row and file reference, as a database that was lost.
fn lose_the_database_rows(station: &Station) {
    for row in station.all() {
        assert!(
            files::find_blocking(&station.database, row.area, &row.path)
                .unwrap()
                .is_some()
        );
        assert!(index::forget_blocking(&station.database, &row.entry.id).unwrap());
    }
    assert_eq!(station.all().len(), 0);
}

#[test]
fn re_indexing_restores_the_rows_from_the_files_and_a_second_run_changes_nothing() {
    let station = station();
    let on_disk = fixture(&station);
    let original = comparable(&station.all());
    assert_eq!(original.len(), 7);
    lose_the_database_rows(&station);

    let report = station.reindex_and_wait();
    assert_eq!(report.state, ReindexState::Finished, "{report:?}");
    // Seven products and the lone file.
    assert_eq!(report.files_seen, 8);
    assert_eq!((report.indexed, report.references_added), (8, 8));
    assert_eq!((report.missing_count, report.errors), (0, 0));
    // What the files carry comes back; the original rows are the same, plus the lone file.
    let restored = comparable(&station.all());
    assert_eq!(restored.len(), 8);
    for (entry, path) in &original {
        let (back, _) = restored.iter().find(|(_, p)| p == path).unwrap();
        // The plugin and the reception are not in the files (unknown after a rebuild); every
        // attribute the index organizes by is. A product that carries no time gets the time of
        // its file, flagged, so only a time the product carries is compared.
        assert_eq!(
            (
                &back.satellite,
                &back.channel,
                &back.region,
                &back.product_type,
                &back.format,
                back.status,
                back.media,
                (!back.time_from_reception).then_some(back.product_time),
                (back.width, back.height, back.bit_depth)
            ),
            (
                &entry.satellite,
                &entry.channel,
                &entry.region,
                &entry.product_type,
                &entry.format,
                entry.status,
                entry.media,
                (!back.time_from_reception).then_some(entry.product_time),
                (entry.width, entry.height, entry.bit_depth)
            ),
            "{path}"
        );
    }
    let lone = restored
        .iter()
        .find(|(_, p)| p.ends_with("lone.bin"))
        .unwrap();
    assert_eq!(lone.0.product_type, "lrit-other");
    assert!(lone.0.time_from_reception);
    assert_eq!(lone.0.status, ReceptionStatus::Unknown);
    // The checksums of the files are the ones recorded.
    for row in station.all() {
        assert_eq!(row.checksum, on_disk[&row.path], "{}", row.path);
    }
    // A second run changes nothing.
    let again = station.reindex_and_wait();
    assert_eq!(
        (
            again.indexed,
            again.updated,
            again.references_added,
            again.missing_count,
            again.errors
        ),
        (0, 0, 0, 0, 0)
    );
    assert_eq!(again.unchanged, 8);
    assert_eq!(comparable(&station.all()), restored);
    assert_eq!(files_of(&station.root), on_disk, "no file was touched");
    station.stop();
}

#[test]
fn files_that_cannot_be_read_are_listed_and_kept_and_missing_files_leave_the_index_only() {
    let station = station();
    let mut on_disk = fixture(&station);
    // A record this version cannot read: the product is still indexed and the file is listed.
    let broken = "goes-19/2023/11/14/image-abi/i1.png.record";
    let path = station.root.join(broken);
    let mut permissions = std::fs::metadata(&path).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(&path, permissions).unwrap();
    std::fs::write(&path, b"this is not a record").unwrap();
    on_disk.insert(broken.to_owned(), files::checksum_of_file(&path).unwrap());
    // A product whose file was deleted outside the application.
    let gone = "goes-19/2023/11/14/emwin-text/w1.txt";
    let victim = station.root.join(gone);
    let mut permissions = std::fs::metadata(&victim).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(&victim, permissions).unwrap();
    std::fs::remove_file(&victim).unwrap();
    on_disk.remove(gone);

    let report = station.reindex_and_wait();
    assert_eq!(report.state, ReindexState::Finished, "{report:?}");
    assert_eq!(report.unparsable, ["goes-19/2023/11/14/image-abi/i1.png"]);
    assert_eq!(report.missing, [gone]);
    assert_eq!(report.missing_count, 1);
    let rows = station.all();
    assert_eq!(
        rows.len(),
        6 + 1,
        "the lone file is indexed, the missing product is gone"
    );
    assert!(rows.iter().all(|r| r.path != gone));
    let unreadable = rows.iter().find(|r| r.path.ends_with("i1.png")).unwrap();
    assert_eq!(
        unreadable.entry.status,
        ReceptionStatus::Unknown,
        "what the record said is not guessed"
    );
    assert_eq!(
        unreadable.entry.width,
        Some(8),
        "the PNG header still gives the size"
    );
    assert_eq!(
        files_of(&station.root),
        on_disk,
        "nothing was deleted or changed"
    );
    station.stop();
}

#[test]
fn a_directory_that_cannot_be_read_never_empties_the_index() {
    let station = station();
    fixture(&station);
    let before = comparable(&station.all());
    let missing_volume = station.root.join("not-there");
    let directory = missing_volume.clone();
    let index = ImageIndex::start(
        station.database.clone(),
        Arc::new(move |_| directory.clone()),
        &EventBus::new(),
        &EventBus::new(),
        8,
        crate::WorkerOptions::fixed(THUMBNAIL_SIZE),
        &station.threads,
    )
    .unwrap();
    index.reindex().unwrap();
    wait("the run ends", || {
        index
            .reindex_report()
            .is_some_and(|r| r.state == ReindexState::Failed)
    });
    assert_eq!(
        index.reindex_report().unwrap().failure,
        Some("image.products_directory_unreadable")
    );
    assert_eq!(comparable(&station.all()), before);
    assert!(index.shutdown_within(hang_bound()));
    station.stop();
}

#[test]
fn a_cancelled_re_indexing_leaves_a_consistent_index_and_the_next_run_completes_it() {
    let station = station();
    // Many small files, so the run is still going when the cancel arrives.
    let directory = station.root.join("goes-19/2023/11/14/bulk");
    std::fs::create_dir_all(&directory).unwrap();
    for n in 0..400 {
        std::fs::write(directory.join(format!("f{n:03}.bin")), format!("file {n}")).unwrap();
    }
    let on_disk = files_of(&station.root);
    station.index.reindex().unwrap();
    assert_eq!(
        station.index.reindex().unwrap_err(),
        crate::ReindexRefused::Running
    );
    assert!(station.index.cancel_reindex());
    wait("the run ends", || {
        station
            .index
            .reindex_report()
            .is_some_and(|r| !matches!(r.state, ReindexState::Running | ReindexState::Cancelling))
    });
    let report = station.index.reindex_report().unwrap();
    assert!(
        matches!(
            report.state,
            ReindexState::Cancelled | ReindexState::Finished
        ),
        "{report:?}"
    );
    // Whatever was done is whole: every row has its reference and its file.
    for row in station.all() {
        assert!(station.root.join(&row.path).is_file());
        assert_eq!(row.checksum, on_disk[&row.path]);
    }
    let next = station.reindex_and_wait();
    assert_eq!(next.state, ReindexState::Finished);
    assert_eq!(
        runtime().block_on(index::count(&station.database)).unwrap(),
        400
    );
    assert_eq!(files_of(&station.root), on_disk);
    station.stop();
}

#[test]
fn indexing_never_fails_the_store_and_a_stopped_index_reports_it() {
    let station = station();
    station.offer(image("a.png", 0, "C13", "Full Disk", "complete"));
    station.expect("indexed", |e| matches!(e, IndexEvent::Indexed { .. }));
    assert!(station.index.shutdown_within(hang_bound()));
    assert_eq!(station.index.state(), StandardState::Stopped);
    assert_eq!(
        station.index.reindex().unwrap_err(),
        crate::ReindexRefused::Unavailable
    );
    // The store goes on writing and its event has no subscriber that blocks it.
    station.offer(image("b.png", 1, "C13", "Full Disk", "complete"));
    wait("the store wrote it", || station.store.status().written == 2);
    assert_eq!(
        station.all().len(),
        1,
        "nothing indexes it until a re-indexing"
    );
    station.stop();
}

// ---- thumbnails (task 089) -----------------------------------------------------------------------

/// A readable 16-bit grayscale PNG of 64 x 48 pixels.
fn gradient_png() -> Vec<u8> {
    crate::thumbnail::tests::encode_test_png(
        64,
        48,
        16,
        0,
        0,
        |x, y| u32::try_from((x * 900 + y * 300) % 65_536).unwrap(),
        |_| 0,
    )
}

fn real_image(name: &str, minute: u64) -> StoredProduct {
    StoredProduct {
        bytes: gradient_png(),
        ..image(name, minute, "C13", "Full Disk", "complete")
    }
}

fn thumbnail_size_of(png: &[u8]) -> (u32, u32) {
    assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    (
        u32::from_be_bytes(png[16..20].try_into().unwrap()),
        u32::from_be_bytes(png[20..24].try_into().unwrap()),
    )
}

fn wait_for_thumbnail(station: &Station, product: &IndexedProduct) -> (Vec<u8>, u32) {
    let mut found = None;
    wait("the thumbnail is made", || {
        if let ThumbnailLookup::Ready { png, size } = station.index.thumbnail(product) {
            found = Some((png, size));
        }
        found.is_some()
    });
    found.unwrap()
}

#[test]
fn a_gif_graphic_gets_its_thumbnail() {
    let mut gif = Vec::new();
    {
        let mut encoder = gif::Encoder::new(&mut gif, 32, 24, &[255, 0, 0, 0, 0, 255]).unwrap();
        let frame = gif::Frame {
            width: 32,
            height: 24,
            buffer: std::borrow::Cow::Owned((0..32 * 24).map(|i| u8::from(i % 32 >= 16)).collect()),
            ..gif::Frame::default()
        };
        encoder.write_frame(&frame).unwrap();
    }
    let station = station();
    station.offer(StoredProduct {
        bytes: gif,
        ..image("a.gif", 0, "C13", "Full Disk", "complete")
    });
    station.expect("indexed", |e| matches!(e, IndexEvent::Indexed { .. }));
    let product = station.all().remove(0);
    let (png, _) = wait_for_thumbnail(&station, &product);
    assert_eq!(thumbnail_size_of(&png), (16, 12));
    // The preview of a GIF (Latest Images) is made too: a JPEG, the GIF has no transparency.
    wait("the preview is made", || {
        matches!(
            station.index.preview(&product),
            crate::rendition::Lookup::Ready(_)
        )
    });
    station.stop();
}

#[test]
fn an_image_gets_its_thumbnail_in_the_cache_and_the_original_is_not_touched() {
    let station = station();
    station.offer(real_image("a.png", 0));
    station.expect("indexed", |e| matches!(e, IndexEvent::Indexed { .. }));
    let originals = files_of(&station.root);
    let product = station.all().remove(0);
    let (png, size) = wait_for_thumbnail(&station, &product);
    assert_eq!(size, THUMBNAIL_SIZE);
    assert_eq!(thumbnail_size_of(&png), (16, 12));
    // It is in the cache area, named from the identifier; the originals are as they were.
    let cached = station.dir.path().join("cache/thumbnails");
    assert_eq!(files_of(&cached).len(), 1);
    assert_eq!(files_of(&station.root), originals);
    assert!(station.index.thumbnail_status().made >= 1);
    // The preview follows the thumbnail (task 219): the worker is idle once it is written.
    wait("the preview is made", || {
        station.index.rendition_status().previews >= 1
    });
    // The cache is regenerable: deleting it loses nothing, the next request makes it again.
    wait("the workers are idle", || station.index.renditions_idle());
    std::fs::remove_dir_all(station.dir.path().join("cache")).unwrap();
    assert_eq!(station.index.thumbnail(&product), ThumbnailLookup::Pending);
    let (again, _) = wait_for_thumbnail(&station, &product);
    assert_eq!(again, png);
    assert_eq!(files_of(&station.root), originals);
    station.stop();
}

#[test]
fn a_new_size_setting_makes_thumbnails_at_the_new_size_on_request() {
    let station = station();
    station.offer(real_image("a.png", 0));
    station.expect("indexed", |e| matches!(e, IndexEvent::Indexed { .. }));
    let product = station.all().remove(0);
    wait_for_thumbnail(&station, &product);
    station.size.store(32, Ordering::Relaxed);
    assert_eq!(station.index.thumbnail_size(), 32);
    assert_eq!(station.index.thumbnail(&product), ThumbnailLookup::Pending);
    let (png, size) = wait_for_thumbnail(&station, &product);
    assert_eq!((size, thumbnail_size_of(&png)), (32, (32, 24)));
    station.stop();
}

#[test]
fn a_corrupt_or_unreadable_image_has_no_thumbnail_and_the_failure_is_reported() {
    let station = station();
    // The record says it is an image; the bytes are not a PNG.
    station.offer(StoredProduct {
        bytes: b"not a png at all".to_vec(),
        ..image("bad.png", 0, "C13", "Full Disk", "complete")
    });
    station.expect("a thumbnail failure", |e| {
        matches!(e, IndexEvent::ThumbnailFailed { .. })
    });
    let bad = station.all().remove(0);
    assert!(matches!(
        station.index.thumbnail(&bad),
        ThumbnailLookup::Unavailable(_)
    ));
    assert_eq!(station.index.thumbnail_status().failed, 1);
    // A product that is not an image never gets one.
    station.offer(text("w.txt", 5));
    wait("the text is indexed", || station.all().len() == 2);
    let text_row = station
        .all()
        .into_iter()
        .find(|p| p.entry.media == Media::Other)
        .unwrap();
    assert_eq!(
        station.index.thumbnail(&text_row),
        ThumbnailLookup::Unavailable("not an image")
    );
    station.stop();
}

// ---- the image content of the viewer (task 090) ----------------------------------------------------

fn wait_for_content(
    station: &Station,
    product: &IndexedProduct,
    plan: crate::ContentPlan,
) -> crate::Content {
    let mut found = None;
    wait("the content is ready", || {
        if let crate::RenditionLookup::Ready(content) = station.index.content(product, plan) {
            found = Some(content);
        }
        found.is_some()
    });
    found.unwrap()
}

fn stored_bytes(station: &Station, product: &IndexedProduct) -> Vec<u8> {
    std::fs::read(station.root.join(&product.path)).unwrap()
}

#[test]
fn a_displayable_original_is_served_as_stored_and_a_deeper_one_gets_a_display_rendition() {
    let station = station();
    let eight = crate::thumbnail::tests::encode_test_png(
        40,
        30,
        8,
        0,
        0,
        |x, y| u32::try_from(x * 5 + y).unwrap(),
        |_| 0,
    );
    station.offer(StoredProduct {
        bytes: eight.clone(),
        ..image("eight.png", 0, "C02", "Full Disk", "complete")
    });
    station.offer(real_image("sixteen.png", 1));
    wait("both are indexed", || station.all().len() == 2);
    let originals = files_of(&station.root);
    let products = station.all();
    let by_depth = |depth| {
        products
            .iter()
            .find(|p| p.entry.bit_depth == Some(depth))
            .unwrap()
            .clone()
    };
    // 8 bits: sent as stored, byte for byte, with the type fixed from the content.
    let product = by_depth(8);
    let plan = crate::ContentPlan::of(&product.entry, None).unwrap();
    assert_eq!(plan, crate::ContentPlan::Original);
    let content = wait_for_content(&station, &product, plan);
    assert_eq!(content.variant, crate::Variant::Original);
    assert_eq!(content.content_type, "image/png");
    assert_eq!(content.bytes, stored_bytes(&station, &product));
    assert_eq!(content.bytes, eight);
    // 16 bits: a display rendition, queued first, then an 8-bit PNG of the same size.
    let product = by_depth(16);
    let plan = crate::ContentPlan::of(&product.entry, None).unwrap();
    assert_eq!(plan, crate::ContentPlan::Display { max_side: 0 });
    let content = wait_for_content(&station, &product, plan);
    assert_eq!(content.variant, crate::Variant::Display);
    assert_eq!(content.content_type, "image/png");
    assert_eq!(thumbnail_size_of(&content.bytes), (64, 48));
    assert_eq!(content.bytes[24], 8, "the rendition is 8 bits");
    let decoded = crate::rendition::decode::decode(content.bytes.clone()).unwrap();
    let source = crate::rendition::decode::decode(stored_bytes(&station, &product)).unwrap();
    assert_eq!(
        decoded, source,
        "the display rendition keeps every pixel of the display mapping"
    );
    assert!(station.index.rendition_status().displays >= 1);
    // The cache is regenerable and the originals were never touched.
    assert_eq!(files_of(&station.root), originals);
    // The workers write into the cache (the thumbnail and the preview of both products): wait
    // until they hold nothing before the directory is removed under them.
    wait("the workers are idle", || station.index.renditions_idle());
    std::fs::remove_dir_all(station.dir.path().join("cache")).unwrap();
    assert!(matches!(
        station.index.content(&product, plan),
        crate::RenditionLookup::Pending
    ));
    assert_eq!(wait_for_content(&station, &product, plan), content);
    assert_eq!(files_of(&station.root), originals);
    station.stop();
}

#[test]
fn a_reduced_size_is_made_once_from_a_larger_original_and_a_text_product_has_no_content() {
    let station = station();
    let wide = crate::thumbnail::tests::encode_test_png(
        1100,
        20,
        8,
        0,
        0,
        |x, _| u32::try_from(x % 256).unwrap(),
        |_| 0,
    );
    station.offer(StoredProduct {
        bytes: wide,
        ..image("wide.png", 0, "C02", "Full Disk", "complete")
    });
    station.offer(text("w.txt", 5));
    wait("both are indexed", || station.all().len() == 2);
    let originals = files_of(&station.root);
    let product = station
        .all()
        .into_iter()
        .find(|p| p.entry.media == Media::Image)
        .unwrap();
    let plan = crate::ContentPlan::of(&product.entry, Some(1024)).unwrap();
    assert_eq!(plan, crate::ContentPlan::Display { max_side: 1024 });
    let content = wait_for_content(&station, &product, plan);
    assert_eq!(thumbnail_size_of(&content.bytes), (1024, 19));
    // Not larger than the asked side: the original.
    assert_eq!(
        crate::ContentPlan::of(&product.entry, Some(2048)),
        Some(crate::ContentPlan::Original)
    );
    assert_eq!(files_of(&station.root), originals);
    let text_row = station
        .all()
        .into_iter()
        .find(|p| p.entry.media == Media::Other)
        .unwrap();
    assert_eq!(crate::ContentPlan::of(&text_row.entry, None), None);
    assert!(matches!(
        station
            .index
            .content(&text_row, crate::ContentPlan::Original),
        crate::RenditionLookup::NotAnImage
    ));
    station.stop();
}

// ---- filters and organization (task 092) -------------------------------------------------------

#[test]
fn a_criterion_with_several_values_matches_any_of_them() {
    let station = station();
    populate(&station);
    let rt = runtime();
    let run = |q: IndexQuery| names(&rt.block_on(index::list(&station.database, &q)).unwrap());
    let base = IndexQuery::default();
    assert_eq!(
        run(IndexQuery {
            satellite: vec!["goes-18".into(), "goes-19".into()],
            ..base.clone()
        }),
        "edcba"
    );
    assert_eq!(
        run(IndexQuery {
            channel: vec!["C02".into(), "C13".into()],
            ..base.clone()
        }),
        "edcba"
    );
    assert_eq!(
        run(IndexQuery {
            status: vec![ReceptionStatus::Incomplete, ReceptionStatus::InProgress],
            ..base.clone()
        }),
        "eb"
    );
    // Different criteria all apply; the values of one criterion are alternatives.
    assert_eq!(
        run(IndexQuery {
            satellite: vec!["goes-19".into()],
            channel: vec!["C02".into(), "C99".into()],
            ..base.clone()
        }),
        "b"
    );
    assert_eq!(
        run(IndexQuery {
            region: vec!["Mesoscale 1".into(), "Mesoscale 2".into()],
            format: vec!["png".into()],
            ..base
        }),
        "eb"
    );
    station.stop();
}

#[test]
fn the_time_of_day_range_is_in_utc_and_inclusive_of_its_last_minute() {
    let station = station();
    populate(&station);
    let rt = runtime();
    let run = |from: Option<u32>, to: Option<u32>| {
        let q = IndexQuery {
            time_of_day_from: from,
            time_of_day_to: to,
            ..IndexQuery::default()
        };
        names(&rt.block_on(index::list(&station.database, &q)).unwrap())
    };
    // The products are at 22:13, 22:23, 22:33, 22:43 and 22:53 (a to e).
    let minute = |h: u32, m: u32| Some(h * 60 + m);
    assert_eq!(run(minute(22, 30), minute(22, 43)), "dc");
    assert_eq!(run(minute(22, 13), minute(22, 13)), "a");
    assert_eq!(run(minute(22, 54), None), "");
    assert_eq!(run(minute(22, 44), None), "e");
    assert_eq!(run(None, minute(22, 12)), "");
    assert_eq!(run(minute(0, 0), minute(23, 59)), "edcba");
    assert_eq!(run(minute(23, 0), None), "");
    station.stop();
}

#[test]
fn the_counts_group_by_satellite_product_type_and_channel_with_the_latest_time() {
    let station = station();
    populate(&station);
    let found = runtime()
        .block_on(index::counts(&station.database))
        .unwrap();
    let at = |minute: u64| Some(UNIX_EPOCH + Duration::from_secs(BASE_TIME + minute * 60));
    let rows = found
        .iter()
        .map(|c| {
            (
                c.satellite.clone().unwrap(),
                c.product_type.clone().unwrap(),
                c.channel.clone().unwrap(),
                c.count,
                c.latest,
            )
        })
        .collect::<Vec<_>>();
    let row = |s: &str, t: &str, c: &str, n: u64, m: u64| {
        (s.to_owned(), t.to_owned(), c.to_owned(), n, at(m))
    };
    assert_eq!(
        rows,
        vec![
            row("goes-18", "image-abi", "C02", 1, 0),
            row("goes-19", "image-abi", "C02", 1, 10),
            row("goes-19", "image-abi", "C13", 2, 40),
            row("goes-19", "image-other", "C13", 1, 30),
        ]
    );
    station.stop();
}

/// Indexes one product of a given media at `minute` after the base time.
#[allow(clippy::too_many_arguments, reason = "a fixture row")]
fn insert_product(
    station: &Station,
    name: &str,
    satellite: &str,
    channel: Option<&str>,
    region: Option<&str>,
    kind: &str,
    media: Media,
    minute: u64,
) {
    let time = UNIX_EPOCH + Duration::from_secs(BASE_TIME + minute * 60);
    let reference = FileReference {
        area: Area::Products,
        path: format!("{satellite}/2023/11/14/{kind}/{name}.png"),
        size: 1,
        checksum: "00".repeat(32),
        layout_version: 1,
        satellite: Some(satellite.to_owned()),
        plugin: "p".to_owned(),
        product_type: kind.to_owned(),
        product_time: time,
        time_from_reception: false,
        stored_at: time,
        reception: None,
        parent_id: None,
    };
    files::record_blocking(&station.database, &reference).unwrap();
    let entry = IndexEntry {
        id: reference.id(),
        satellite: Some(satellite.to_owned()),
        channel: channel.map(str::to_owned),
        region: region.map(str::to_owned),
        product_type: kind.to_owned(),
        format: Some("png".to_owned()),
        status: ReceptionStatus::Complete,
        media,
        product_time: time,
        time_from_reception: false,
        width: Some(64),
        height: Some(32),
        bit_depth: None,
        reception: None,
        indexed_at: time,
        rule: None,
        title: None,
    };
    index::upsert_blocking(&station.database, &entry).unwrap();
}

#[test]
fn the_latest_per_product_keeps_the_newest_image_of_each_kind_channel_and_region() {
    let station = station();
    let add = |name: &str,
               sat: &str,
               ch: Option<&str>,
               region: Option<&str>,
               kind: &str,
               media: Media,
               minute: u64| {
        insert_product(&station, name, sat, ch, region, kind, media, minute);
    };
    add(
        "old",
        "goes-19",
        Some("C13"),
        Some("Full Disk"),
        "image-abi",
        Media::Image,
        0,
    );
    add(
        "new",
        "goes-19",
        Some("C13"),
        Some("Full Disk"),
        "image-abi",
        Media::Image,
        20,
    );
    add(
        "meso",
        "goes-19",
        Some("C13"),
        Some("Mesoscale 1"),
        "image-abi",
        Media::Image,
        5,
    );
    add(
        "vis",
        "goes-19",
        Some("C02"),
        Some("Full Disk"),
        "image-abi",
        Media::Image,
        3,
    );
    add(
        "bare",
        "GOES-19",
        None,
        None,
        "image-other",
        Media::Image,
        7,
    );
    add(
        "text",
        "goes-19",
        Some("C13"),
        Some("Full Disk"),
        "text",
        Media::Other,
        50,
    );
    add(
        "foreign",
        "goes-18",
        Some("C13"),
        Some("Full Disk"),
        "image-abi",
        Media::Image,
        60,
    );
    let rows = runtime()
        .block_on(index::latest_per_product(&station.database, "Goes-19"))
        .unwrap();
    let found = rows
        .iter()
        .map(|e| {
            (
                e.product_type.clone(),
                e.channel.clone(),
                e.region.clone(),
                e.product_time,
            )
        })
        .collect::<Vec<_>>();
    let at = |minute: u64| UNIX_EPOCH + Duration::from_secs(BASE_TIME + minute * 60);
    let some = |s: &str| Some(s.to_owned());
    assert_eq!(
        found,
        vec![
            (
                "image-abi".to_owned(),
                some("C02"),
                some("Full Disk"),
                at(3)
            ),
            (
                "image-abi".to_owned(),
                some("C13"),
                some("Full Disk"),
                at(20)
            ),
            (
                "image-abi".to_owned(),
                some("C13"),
                some("Mesoscale 1"),
                at(5)
            ),
            ("image-other".to_owned(), None, None, at(7)),
        ],
        "newest per kind, channel and region; other media and other satellites left out"
    );
    station.stop();
}

/// Task 270: the products that have no channel are told apart by their title, so the ABI level 2
/// products of one satellite are not one card; a row without a title is one line, as before.
#[test]
fn the_latest_per_product_keeps_a_card_for_each_title_of_the_products_without_a_channel() {
    let station = station();
    let titled = |name: &str, title: Option<&str>, minute: u64| {
        insert_product(
            &station,
            name,
            "goes-19",
            None,
            Some("Full Disk"),
            "image-abi",
            Media::Image,
            minute,
        );
        let product = station
            .all()
            .into_iter()
            .find(|p| p.path.ends_with(&format!("{name}.png")))
            .unwrap();
        let mut entry = product.entry;
        entry.title = title.map(str::to_owned);
        index::upsert_blocking(&station.database, &entry).unwrap();
    };
    titled("acha-old", Some("ACHA"), 0);
    titled("acha-new", Some("ACHA"), 10);
    titled("lst", Some("LST"), 5);
    titled("before-the-title", None, 3);
    let rows = runtime()
        .block_on(index::latest_per_product(&station.database, "goes-19"))
        .unwrap();
    let mut found: Vec<(Option<String>, std::time::SystemTime)> = rows
        .iter()
        .map(|e| (e.title.clone(), e.product_time))
        .collect();
    found.sort();
    let at = |minute: u64| UNIX_EPOCH + Duration::from_secs(BASE_TIME + minute * 60);
    assert_eq!(
        found,
        vec![
            (None, at(3)),
            (Some("ACHA".to_owned()), at(10)),
            (Some("LST".to_owned()), at(5)),
        ]
    );
    station.stop();
}

#[test]
fn the_latest_per_product_is_bounded_to_the_limit() {
    let station = station();
    for n in 0..(u64::from(index::MAX_LATEST_ROWS) + 15) {
        let region = format!("R{n:03}");
        insert_product(
            &station,
            &format!("p{n}"),
            "goes-19",
            Some("C13"),
            Some(&region),
            "image-abi",
            Media::Image,
            n,
        );
    }
    let rows = runtime()
        .block_on(index::latest_per_product(&station.database, "goes-19"))
        .unwrap();
    assert_eq!(rows.len(), index::MAX_LATEST_ROWS as usize);
    station.stop();
}

#[test]
fn a_series_is_one_product_in_a_range_oldest_first_and_bounded_to_the_newest_rows() {
    let station = station();
    let add = |name: &str,
               sat: &str,
               ch: Option<&str>,
               region: Option<&str>,
               kind: &str,
               media: Media,
               minute: u64| {
        insert_product(&station, name, sat, ch, region, kind, media, minute);
    };
    for minute in [30, 0, 10, 20, 40] {
        add(
            &format!("c13-{minute}"),
            "goes-19",
            Some("C13"),
            Some("Full Disk"),
            "image-abi",
            Media::Image,
            minute,
        );
    }
    add(
        "other-channel",
        "goes-19",
        Some("C02"),
        Some("Full Disk"),
        "image-abi",
        Media::Image,
        15,
    );
    add(
        "other-region",
        "goes-19",
        Some("C13"),
        Some("Mesoscale 1"),
        "image-abi",
        Media::Image,
        16,
    );
    add(
        "other-satellite",
        "goes-18",
        Some("C13"),
        Some("Full Disk"),
        "image-abi",
        Media::Image,
        17,
    );
    add(
        "other-media",
        "goes-19",
        Some("C13"),
        Some("Full Disk"),
        "image-abi",
        Media::Other,
        18,
    );
    add(
        "bare-1",
        "goes-19",
        None,
        None,
        "image-other",
        Media::Image,
        5,
    );
    add(
        "bare-2",
        "GOES-19",
        None,
        None,
        "image-other",
        Media::Image,
        25,
    );
    let at = |minute: u64| UNIX_EPOCH + Duration::from_secs(BASE_TIME + minute * 60);
    let key = |channel: Option<&str>, region: Option<&str>, kind: &str| index::SeriesKey {
        satellite: "Goes-19".to_owned(),
        product_type: kind.to_owned(),
        channel: channel.map(str::to_owned),
        region: region.map(str::to_owned),
        rule: None,
    };
    let rt = runtime();
    let times = |rows: &[IndexEntry]| rows.iter().map(|e| e.product_time).collect::<Vec<_>>();
    let c13 = key(Some("C13"), Some("Full Disk"), "image-abi");
    // The range is closed at its start and open at its end; the order is oldest first.
    let rows = rt
        .block_on(index::series(&station.database, &c13, at(0), at(40), 96))
        .unwrap();
    assert_eq!(times(&rows), vec![at(0), at(10), at(20), at(30)]);
    let rows = rt
        .block_on(index::series(&station.database, &c13, at(10), at(41), 96))
        .unwrap();
    assert_eq!(times(&rows), vec![at(10), at(20), at(30), at(40)]);
    // One row beyond the limit is returned, the newest ones, so the caller can tell it was cut.
    let rows = rt
        .block_on(index::series(&station.database, &c13, at(0), at(100), 3))
        .unwrap();
    assert_eq!(times(&rows), vec![at(10), at(20), at(30), at(40)]);
    // A product with no channel and no region is a series of its own.
    let bare = key(None, None, "image-other");
    let rows = rt
        .block_on(index::series(&station.database, &bare, at(0), at(100), 96))
        .unwrap();
    assert_eq!(times(&rows), vec![at(5), at(25)]);
    // Nothing matches.
    let none = key(Some("C99"), Some("Full Disk"), "image-abi");
    assert!(
        rt.block_on(index::series(&station.database, &none, at(0), at(100), 96))
            .unwrap()
            .is_empty()
    );
    station.stop();
}

#[test]
fn the_facets_count_each_value_under_the_other_filters() {
    let station = station();
    populate(&station);
    let rt = runtime();
    let facets = |q: IndexQuery| rt.block_on(index::facets(&station.database, &q)).unwrap();
    let pairs = |facet: &index::Facet| {
        facet
            .values
            .iter()
            .map(|v| (v.value.clone(), v.count))
            .collect::<Vec<_>>()
    };
    let owned = |items: &[(&str, u64)]| {
        items
            .iter()
            .map(|(v, c)| ((*v).to_owned(), *c))
            .collect::<Vec<_>>()
    };
    let all = facets(IndexQuery::default());
    assert_eq!(
        pairs(&all.satellite),
        owned(&[("goes-19", 4), ("goes-18", 1)])
    );
    assert_eq!(pairs(&all.channel), owned(&[("C13", 3), ("C02", 2)]));
    assert_eq!(
        pairs(&all.region),
        owned(&[("Full Disk", 3), ("Mesoscale 1", 1), ("Mesoscale 2", 1)])
    );
    assert_eq!(
        pairs(&all.product_type),
        owned(&[("image-abi", 4), ("image-other", 1)])
    );
    assert_eq!(pairs(&all.format), owned(&[("png", 4), ("jpg", 1)]));
    assert_eq!(
        pairs(&all.status),
        owned(&[("complete", 3), ("in_progress", 1), ("incomplete", 1)])
    );
    assert!(!all.satellite.truncated);
    let at = |minute: u64| UNIX_EPOCH + Duration::from_secs(BASE_TIME + minute * 60);
    assert_eq!((all.earliest, all.latest), (Some(at(0)), Some(at(40))));

    // A criterion is counted under the others, never under its own filter.
    let channel = facets(IndexQuery {
        channel: vec!["C13".into()],
        ..IndexQuery::default()
    });
    assert_eq!(
        pairs(&channel.channel),
        owned(&[("C13", 3), ("C02", 2)]),
        "its own filter is left out"
    );
    assert_eq!(pairs(&channel.satellite), owned(&[("goes-19", 3)]));
    assert_eq!(
        pairs(&channel.status),
        owned(&[("complete", 2), ("in_progress", 1)])
    );
    // The date range and the time of day do not narrow the bounds, but they narrow the counts.
    let ranged = facets(IndexQuery {
        from: Some(at(25)),
        time_of_day_from: Some(22 * 60 + 40),
        ..IndexQuery::default()
    });
    assert_eq!(pairs(&ranged.channel), owned(&[("C13", 2)]));
    assert_eq!(
        (ranged.earliest, ranged.latest),
        (Some(at(0)), Some(at(40)))
    );
    // Nothing matches: no value and no bounds.
    let none = facets(IndexQuery {
        channel: vec!["C99".into()],
        ..IndexQuery::default()
    });
    assert!(none.satellite.values.is_empty() && none.earliest.is_none() && none.latest.is_none());
    // Only the media asked for is counted.
    let others = facets(IndexQuery {
        media: Some(Media::Other),
        ..IndexQuery::default()
    });
    assert_eq!(others.channel.values, Vec::new());
    station.stop();
}

#[test]
fn the_facets_of_an_empty_index_are_empty() {
    let station = station();
    let facets = runtime()
        .block_on(index::facets(&station.database, &IndexQuery::default()))
        .unwrap();
    assert_eq!(facets, index::Facets::default());
    station.stop();
}

#[test]
fn a_grouped_listing_keeps_the_groups_together_and_pages_through_them() {
    let station = station();
    populate(&station);
    let rt = runtime();
    let list = |q: IndexQuery| names(&rt.block_on(index::list(&station.database, &q)).unwrap());
    let base = IndexQuery::default();
    // Channel groups ascending, the newest first inside each.
    assert_eq!(
        list(IndexQuery {
            group: Some(index::GroupKey::Channel),
            ..base.clone()
        }),
        "baedc"
    );
    // Sorting inside the groups: oldest first.
    assert_eq!(
        list(IndexQuery {
            group: Some(index::GroupKey::Channel),
            descending: false,
            ..base.clone()
        }),
        "abcde"
    );
    // By status, then by the chosen sort.
    assert_eq!(
        list(IndexQuery {
            group: Some(index::GroupKey::Status),
            ..base.clone()
        }),
        "dcaeb"
    );
    // Paging across a group boundary neither repeats nor skips a row.
    let paged: String = [0, 2, 4]
        .into_iter()
        .map(|offset| {
            list(IndexQuery {
                group: Some(index::GroupKey::Channel),
                limit: 2,
                offset,
                ..base.clone()
            })
        })
        .collect();
    assert_eq!(paged, "baedc");
    // The counts of the groups come from the index and cover every page.
    let groups = |key, q: IndexQuery| {
        rt.block_on(index::groups(
            &station.database,
            &IndexQuery {
                group: Some(key),
                ..q
            },
        ))
        .unwrap()
        .unwrap()
    };
    let (by_channel, truncated) = groups(index::GroupKey::Channel, base.clone());
    assert!(!truncated);
    assert_eq!(
        by_channel
            .iter()
            .map(|g| (g.value.clone().unwrap(), g.count))
            .collect::<Vec<_>>(),
        vec![("C02".to_owned(), 2), ("C13".to_owned(), 3)]
    );
    let (by_day, _) = groups(index::GroupKey::Date, base.clone());
    assert_eq!(by_day.len(), 1);
    assert_eq!(by_day[0].count, 5);
    let day_start = (BASE_TIME / 86_400 * 86_400 * 1_000_000).to_string();
    assert_eq!(by_day[0].value.as_deref(), Some(day_start.as_str()));
    let (filtered, _) = groups(
        index::GroupKey::Region,
        IndexQuery {
            satellite: vec!["goes-19".into()],
            ..base.clone()
        },
    );
    assert_eq!(
        filtered.iter().map(|g| g.count).collect::<Vec<_>>(),
        vec![2, 1, 1]
    );
    assert!(
        rt.block_on(index::groups(&station.database, &base))
            .unwrap()
            .is_none()
    );
    // The neighbors follow the grouped order.
    let query = IndexQuery {
        group: Some(index::GroupKey::Channel),
        ..base
    };
    let ids: Vec<String> = rt
        .block_on(index::list(&station.database, &query))
        .unwrap()
        .items
        .iter()
        .map(|p| p.entry.id.clone())
        .collect();
    let middle = rt
        .block_on(index::neighbors(&station.database, &query, &ids[2]))
        .unwrap()
        .unwrap();
    assert_eq!(
        (
            middle.previous.as_ref(),
            middle.next.as_ref(),
            middle.position
        ),
        (Some(&ids[1]), Some(&ids[3]), 3)
    );
    station.stop();
}

/// One image row with the given channel, written straight into the index.
fn put(station: &Station, name: &str, channel: &str, seconds: u64) {
    let time = UNIX_EPOCH + Duration::from_secs(BASE_TIME + seconds);
    let reference = FileReference {
        area: Area::Products,
        path: format!("goes-19/bulk/{name}.png"),
        size: 1,
        checksum: "00".repeat(32),
        layout_version: 1,
        satellite: Some("goes-19".to_owned()),
        plugin: "p".to_owned(),
        product_type: "image-abi".to_owned(),
        product_time: time,
        time_from_reception: false,
        stored_at: time,
        reception: None,
        parent_id: None,
    };
    files::record_blocking(&station.database, &reference).unwrap();
    let entry = IndexEntry {
        id: reference.id(),
        satellite: Some("goes-19".to_owned()),
        channel: Some(channel.to_owned()),
        region: Some(format!("R{}", seconds % 7)),
        product_type: "image-abi".to_owned(),
        format: Some("png".to_owned()),
        status: if seconds.is_multiple_of(5) {
            ReceptionStatus::Incomplete
        } else {
            ReceptionStatus::Complete
        },
        media: Media::Image,
        product_time: time,
        time_from_reception: false,
        width: None,
        height: None,
        bit_depth: None,
        reception: None,
        indexed_at: time,
        rule: None,
        title: None,
    };
    index::upsert_blocking(&station.database, &entry).unwrap();
}

#[test]
fn a_facet_holds_at_most_two_hundred_values_and_says_when_there_are_more() {
    let station = station();
    for n in 0..205 {
        put(&station, &format!("p{n}"), &format!("CH{n:03}"), n);
    }
    let facets = runtime()
        .block_on(index::facets(&station.database, &IndexQuery::default()))
        .unwrap();
    assert_eq!(facets.channel.values.len(), index::MAX_FACET_VALUES);
    assert!(facets.channel.truncated);
    assert!(!facets.satellite.truncated);
    let groups = runtime()
        .block_on(index::groups(
            &station.database,
            &IndexQuery {
                group: Some(index::GroupKey::Channel),
                ..IndexQuery::default()
            },
        ))
        .unwrap()
        .unwrap();
    assert_eq!(groups.0.len(), index::MAX_FACET_VALUES);
    assert!(groups.1);
    station.stop();
}

/// Measures the facet and the list queries on an index of a realistic size (run with
/// `cargo test -p swr-image --release measure_the_filter_queries -- --ignored --nocapture`).
#[allow(clippy::print_stdout, reason = "the figures are the output")]
#[test]
#[ignore = "a measurement, not a check"]
fn measure_the_filter_queries_on_a_large_index() {
    let station = station();
    let rows: u64 = std::env::var("SWR_MEASURE_ROWS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(30_000);
    let started = Instant::now();
    for n in 0..rows {
        put(
            &station,
            &format!("m{n}"),
            &format!("C{:02}", n % 16 + 1),
            n * 600,
        );
    }
    println!("filled {rows} rows in {:?}", started.elapsed());
    let rt = runtime();
    let time = |what: &str, run: &dyn Fn()| {
        let started = Instant::now();
        for _ in 0..5 {
            run();
        }
        println!("{what}: {:?} per query", started.elapsed() / 5);
    };
    let base = IndexQuery {
        media: Some(Media::Image),
        limit: 48,
        ..IndexQuery::default()
    };
    let filtered = IndexQuery {
        channel: vec!["C03".into(), "C07".into()],
        status: vec![ReceptionStatus::Complete],
        time_of_day_from: Some(6 * 60),
        time_of_day_to: Some(18 * 60),
        ..base.clone()
    };
    time("facets, no filter", &|| {
        drop(
            rt.block_on(index::facets(&station.database, &base))
                .unwrap(),
        );
    });
    time("facets, filtered", &|| {
        drop(
            rt.block_on(index::facets(&station.database, &filtered))
                .unwrap(),
        );
    });
    time("list, newest first", &|| {
        drop(rt.block_on(index::list(&station.database, &base)).unwrap());
    });
    time("list, filtered", &|| {
        drop(
            rt.block_on(index::list(&station.database, &filtered))
                .unwrap(),
        );
    });
    let by_channel = IndexQuery {
        group: Some(index::GroupKey::Channel),
        offset: 24_000,
        ..base.clone()
    };
    time("list, grouped by channel, deep page", &|| {
        drop(
            rt.block_on(index::list(&station.database, &by_channel))
                .unwrap(),
        );
    });
    time("groups by channel", &|| {
        drop(
            rt.block_on(index::groups(&station.database, &by_channel))
                .unwrap(),
        );
    });
    let by_day = IndexQuery {
        group: Some(index::GroupKey::Date),
        ..base
    };
    time("groups by date", &|| {
        drop(
            rt.block_on(index::groups(&station.database, &by_day))
                .unwrap(),
        );
    });
    station.stop();
}
