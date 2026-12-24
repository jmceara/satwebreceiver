// SPDX-License-Identifier: GPL-3.0-or-later

//! The marked views and the marking thread (task 397, ADR-043) through the real store, index and
//! workers: a rendition of a view is made from the marked file, the thread makes the files of new and
//! existing products newest first and regenerates them when the mark changes, resumes from the disk,
//! can be cancelled, goes on after a failure and cleans what nothing serves.

use std::sync::atomic::AtomicU32;

use super::*;
use crate::content::ContentPlan;
use crate::normalize::readable;
use crate::rendition::decode::decode_samples_any;
use crate::thumbnail::tests::encode_test_png;
use crate::watermark::{Mark, MarkingPlan, MarkingState, Wanted, view_id};

const WIDTH: u32 = 200;
const HEIGHT: u32 = 100;
/// The gray of the pictures: a mark at full opacity is far above it.
const GRAY: u32 = 10;

fn watermark(text: &str) -> swr_config::Watermark {
    let mut settings = swr_config::Watermark {
        scope: swr_config::WatermarkScope::PublicGallery,
        ..swr_config::Watermark::default()
    };
    text.clone_into(&mut settings.text.content);
    settings.text.opacity = swr_config::Real(1.0);
    settings.text.outline.enabled = false;
    settings.shadow.enabled = false;
    settings.placement.x = swr_config::Real(0.5);
    settings.placement.y = swr_config::Real(0.5);
    settings.placement.width = swr_config::Real(0.9);
    settings.placement.height = swr_config::Real(0.6);
    settings
}

fn mark_of(station: &Station, text: &str) -> Arc<Mark> {
    Arc::new(Mark::new(&watermark(text), "Station", station.dir.path()).unwrap())
}

fn picture(name: &str, minute: u64) -> StoredProduct {
    let mut stored = image(name, minute, "C13", "Full Disk", "complete");
    stored.bytes = encode_test_png(WIDTH, HEIGHT, 8, 0, 0, |_, _| GRAY, |_| 0);
    stored.record = stored
        .record
        .replace("image.columns=8", &format!("image.columns={WIDTH}"))
        .replace("image.lines=8", &format!("image.lines={HEIGHT}"));
    stored
}

fn stored(station: &Station, names: &[(&str, u64)]) -> Vec<IndexedProduct> {
    for (name, minute) in names {
        station.offer(picture(name, *minute));
    }
    wait("the products are indexed", || {
        station.all().len() == names.len()
    });
    let mut all = station.all();
    all.sort_by_key(|p| p.entry.product_time);
    all
}

/// The brightest sample of a picture.
fn brightest(file: &[u8]) -> u16 {
    let samples = decode_samples_any(readable(file.to_vec()).unwrap()).unwrap();
    *samples.samples.iter().max().unwrap()
}

/// A source that makes `mark` for everything it is given, as fast as asked.
fn source(
    station: &Station,
    mark: &Arc<std::sync::Mutex<Arc<Mark>>>,
    per_minute: &Arc<AtomicU32>,
    published: crate::watermark::PublishedTest,
) {
    let mark = Arc::clone(mark);
    let per_minute = Arc::clone(per_minute);
    station.index.set_marking_source(Arc::new(move || {
        Wanted::On(MarkingPlan {
            mark: Arc::clone(&mark.lock().unwrap()),
            jpeg_quality: 85,
            published: Arc::clone(&published),
            window_start: UNIX_EPOCH,
            per_minute: per_minute.load(Ordering::Relaxed),
        })
    }));
}

fn everything() -> crate::watermark::PublishedTest {
    Arc::new(|_, _| true)
}

fn wait_idle(station: &Station, ready: u64) {
    wait("the marking is idle and complete", || {
        let status = station.index.marking_status();
        status.state == MarkingState::Idle && status.ready == ready && status.out_of_date == 0
    });
}

#[test]
fn a_view_is_the_marked_file_and_its_renditions_come_from_it() {
    let station = station();
    let product = stored(&station, &[("a.png", 0)]).remove(0);
    let mark = mark_of(&station, "SKY");
    assert!(
        station.index.marked_view(&product, &mark).is_none(),
        "no marked file, no view: the original is never the answer"
    );
    let original = std::fs::read(station.root.join(&product.path)).unwrap();
    assert_eq!(brightest(&original), u16::try_from(GRAY).unwrap());
    station.index.mark_product(&product, &mark, 85).unwrap();
    let view = station.index.marked_view(&product, &mark).unwrap();
    assert_eq!(view.entry.id, view_id(&product.entry.id, mark.hash()));
    assert_ne!(view.entry.id, product.entry.id);
    assert_ne!(view.checksum, product.checksum);

    // The browser image of the view is the marked file.
    let plan = ContentPlan::of(&view.entry, None).unwrap();
    let crate::rendition::Lookup::Ready(content) = station.index.content(&view, plan) else {
        panic!("a stored PNG is sent as stored");
    };
    assert!(brightest(&content.bytes) > 100, "the mark is in the pixels");
    // The thumbnail is made by the workers from the marked file.
    let mut thumbnail = None;
    wait("the thumbnail of the view", || {
        if let crate::ThumbnailLookup::Ready { png, .. } = station.index.thumbnail(&view) {
            thumbnail = Some(png);
            true
        } else {
            false
        }
    });
    assert!(brightest(&thumbnail.unwrap()) > 100);
    // The thumbnail of the original is another file, unmarked.
    let mut unmarked = None;
    wait("the thumbnail of the original", || {
        if let crate::ThumbnailLookup::Ready { png, .. } = station.index.thumbnail(&product) {
            unmarked = Some(png);
            true
        } else {
            false
        }
    });
    assert!(brightest(&unmarked.unwrap()) <= u16::try_from(GRAY).unwrap() + 2);
    // The preview too.
    let mut preview = None;
    wait("the preview of the view", || {
        if let crate::RenditionLookup::Ready(found) = station.index.preview(&view) {
            preview = Some(found.jpeg);
            true
        } else {
            false
        }
    });
    assert!(brightest(&preview.unwrap()) > 60);
    // The original is untouched.
    assert_eq!(
        std::fs::read(station.root.join(&product.path)).unwrap(),
        original
    );
    station.stop();
}

#[test]
fn another_mark_is_another_view_and_the_old_file_is_gone() {
    let station = station();
    let product = stored(&station, &[("a.png", 0)]).remove(0);
    let (one, two) = (mark_of(&station, "ONE"), mark_of(&station, "TWO"));
    assert_ne!(one.hash(), two.hash());
    station.index.mark_product(&product, &one, 85).unwrap();
    let first = station.index.marked_view(&product, &one).unwrap();
    station.index.mark_product(&product, &two, 85).unwrap();
    assert!(station.index.marked_file(&product, &one).is_none());
    assert!(station.index.marked_view(&product, &one).is_none());
    let second = station.index.marked_view(&product, &two).unwrap();
    assert_ne!(
        first.entry.id, second.entry.id,
        "the cache keys carry the hash"
    );
    station.stop();
}

#[test]
fn the_thread_marks_what_exists_and_what_arrives_and_regenerates_when_the_mark_changes() {
    let station = station();
    let products = stored(&station, &[("a.png", 0), ("b.png", 1), ("c.png", 2)]);
    let mark = Arc::new(std::sync::Mutex::new(mark_of(&station, "ONE")));
    let pace = Arc::new(AtomicU32::new(60_000));
    source(&station, &mark, &pace, everything());
    wait_idle(&station, 3);
    let first = mark.lock().unwrap().clone();
    for product in &products {
        assert!(station.index.marked_file(product, &first).is_some());
        assert!(station.index.is_marked(&product.entry.id, &first));
    }
    assert_eq!(station.index.marking_status().made, 3);

    // A product that arrives is marked without a pass.
    station.offer(picture("d.png", 3));
    wait_idle(&station, 4);
    assert_eq!(station.index.marking_status().made, 4);

    // Another mark: every file is made again and the old ones go.
    let second = mark_of(&station, "TWO");
    *mark.lock().unwrap() = Arc::clone(&second);
    wait("the thread sees the new mark", || {
        station.index.marking_status().hash.as_deref() == Some(second.hash())
    });
    wait_idle(&station, 4);
    for product in station.all() {
        assert!(station.index.marked_file(&product, &second).is_some());
        assert!(station.index.marked_file(&product, &first).is_none());
        assert!(!station.index.is_marked(&product.entry.id, &first));
    }
    assert_eq!(station.index.marking_status().made, 8);
    station.stop();
}

#[test]
fn the_thread_resumes_from_the_disk_and_ignores_what_is_not_published() {
    let station = station();
    let products = stored(&station, &[("a.png", 0), ("b.png", 1), ("c.png", 2)]);
    let mark = mark_of(&station, "SKY");
    // A previous run made one file.
    station.index.mark_product(&products[2], &mark, 85).unwrap();
    let hidden = products[0].entry.id.clone();
    let published: crate::watermark::PublishedTest = Arc::new(move |entry, _| entry.id != hidden);
    let shared_mark = Arc::new(std::sync::Mutex::new(Arc::clone(&mark)));
    source(
        &station,
        &shared_mark,
        &Arc::new(AtomicU32::new(60_000)),
        published,
    );
    wait_idle(&station, 2);
    assert_eq!(
        station.index.marking_status().made,
        1,
        "only the missing published one was made"
    );
    assert!(station.index.marked_file(&products[0], &mark).is_none());
    assert!(station.index.marked_file(&products[1], &mark).is_some());
    station.stop();
}

#[test]
fn a_cancelled_pass_stops_and_a_request_resumes_it() {
    let station = station();
    let products = stored(
        &station,
        &[("a.png", 0), ("b.png", 1), ("c.png", 2), ("d.png", 3)],
    );
    let mark = Arc::new(std::sync::Mutex::new(mark_of(&station, "SKY")));
    // One product every ten seconds: the pass is still running when it is cancelled.
    let pace = Arc::new(AtomicU32::new(6));
    source(&station, &mark, &pace, everything());
    wait("the first file", || {
        station.index.marking_status().made == 1
    });
    assert!(station.index.cancel_marking());
    wait("the pass is cancelled", || {
        station.index.marking_status().state == MarkingState::Cancelled
    });
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(
        station.index.marking_status().made,
        1,
        "nothing is made after a cancel"
    );
    assert_eq!(
        products
            .iter()
            .filter(|p| station
                .index
                .marked_file(p, &mark.lock().unwrap())
                .is_some())
            .count(),
        1
    );
    pace.store(60_000, Ordering::Relaxed);
    assert!(station.index.regenerate_marks());
    wait_idle(&station, 4);
    station.stop();
}

#[test]
fn one_failure_does_not_stop_the_pass_and_is_counted() {
    let station = station();
    // A truncated PNG cannot be decoded.
    station.offer(image("bad.png", 0, "C13", "Full Disk", "complete"));
    station.offer(picture("good.png", 1));
    wait("the products are indexed", || station.all().len() == 2);
    let mark = Arc::new(std::sync::Mutex::new(mark_of(&station, "SKY")));
    source(
        &station,
        &mark,
        &Arc::new(AtomicU32::new(60_000)),
        everything(),
    );
    wait("the good one is ready", || {
        let status = station.index.marking_status();
        status.ready == 1 && status.unmarkable == 1 && status.state == MarkingState::Idle
    });
    assert!(station.index.marking_status().last_error.is_some());
    // Not ready: it is not listed and not served.
    let bad = station.all().into_iter().find(|p| p.size < 100).unwrap();
    assert!(
        !station
            .index
            .is_marked(&bad.entry.id, &mark.lock().unwrap())
    );
    station.stop();
}

#[test]
fn nothing_is_made_while_the_scope_does_not_ask() {
    let station = station();
    stored(&station, &[("a.png", 0)]);
    station
        .index
        .set_marking_source(Arc::new(|| Wanted::Unavailable("the logo is missing")));
    wait("unavailable", || {
        station.index.marking_status().state == MarkingState::Unavailable
    });
    assert_eq!(station.index.marking_status().made, 0);
    station.index.set_marking_source(Arc::new(|| Wanted::Off));
    wait("off", || {
        station.index.marking_status().state == MarkingState::Off
    });
    assert!(!station.index.regenerate_marks());
    station.stop();
}

#[test]
fn the_sweep_deletes_old_marks_orphans_and_dead_views() {
    let station = station();
    let product = stored(&station, &[("a.png", 0)]).remove(0);
    let (one, two) = (mark_of(&station, "ONE"), mark_of(&station, "TWO"));
    let cache = station.dir.path().join("cache");
    // A file of an old mark beside the current one (apply_watermark would delete it: write it by hand).
    station.index.mark_product(&product, &one, 85).unwrap();
    let old =
        swr_storage::cache::marked_path(&cache, &product.entry.id, one.hash(), "png").unwrap();
    let current =
        swr_storage::cache::marked_path(&cache, &product.entry.id, two.hash(), "png").unwrap();
    swr_storage::cache::write(&current, b"current").unwrap();
    // The product of an id nobody knows.
    let orphan_id = "f".repeat(32);
    let orphan = swr_storage::cache::marked_path(&cache, &orphan_id, two.hash(), "png").unwrap();
    swr_storage::cache::write(&orphan, b"orphan").unwrap();
    // A view of the old mark.
    station.index.marked_view(&product, &one).unwrap();
    let view_directory =
        swr_storage::cache::rendition_directory(&cache, &view_id(&product.entry.id, one.hash()))
            .unwrap();
    assert!(view_directory.exists());

    let database = station.database.clone();
    let swept = crate::watermark::sweep(&cache, two.hash(), &move |id| {
        swr_storage::index::get_blocking(&database, id)
            .unwrap()
            .is_some()
    });
    assert!(!old.exists(), "a file of an old mark is deleted");
    assert!(
        !orphan.exists(),
        "the file of a product that is gone is deleted"
    );
    assert!(current.exists());
    assert!(
        !view_directory.exists(),
        "the view of an old mark is deleted"
    );
    assert_eq!(swept.removed, 3);
    assert_eq!(swept.bytes, 7);
    station.stop();
}

/// The peak resident memory of the process in KiB (Linux), 0 elsewhere.
fn peak_kib() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|text| {
            text.lines().find_map(|line| {
                line.strip_prefix("VmHWM:")?
                    .split_whitespace()
                    .next()?
                    .parse()
                    .ok()
            })
        })
        .unwrap_or(0)
}

/// A full-disk 8-bit gray picture (5424 x 5424) with a gradient, as the receiver stores them.
fn full_disk(name: &str, minute: u64) -> StoredProduct {
    const SIDE: u32 = 5424;
    let mut stored = image(name, minute, "C13", "Full Disk", "complete");
    stored.bytes = encode_test_png(
        SIDE,
        SIDE,
        8,
        0,
        0,
        |x, y| u32::try_from((x / 24 + y / 24) % 200).unwrap() + 20,
        |_| 0,
    );
    stored.record = stored
        .record
        .replace("image.columns=8", &format!("image.columns={SIDE}"))
        .replace("image.lines=8", &format!("image.lines={SIDE}"));
    stored
}

/// Not a check: the time and the memory of marking full-disk images, one by one and by the marking
/// thread, for `docs/modules/swr-image.md`. Run in release mode on the machine to measure:
/// `cargo test -p swr-image --release --lib measure_marking_a_full_disk -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a check: prints times"]
fn measure_marking_a_full_disk() {
    const PRODUCTS: usize = 6;
    let station = station();
    let names: Vec<(String, u64)> = (0..PRODUCTS)
        .map(|n| (format!("fd{n}.png"), n as u64 * 10))
        .collect();
    for (name, minute) in &names {
        station.offer(full_disk(name, *minute));
    }
    wait("the full disks are indexed", || {
        station.all().len() == PRODUCTS
    });
    let products = station.all();
    let size = std::fs::metadata(station.root.join(&products[0].path))
        .unwrap()
        .len();
    println!(
        "source file: {} KiB, peak before marking: {} KiB",
        size / 1024,
        peak_kib()
    );
    let mark = mark_of(&station, "{station} {satellite} {channel} {time}");
    let mut times = Vec::new();
    for product in products.iter().take(3) {
        let start = std::time::Instant::now();
        station.index.mark_product(product, &mark, 85).unwrap();
        times.push(start.elapsed().as_secs_f64());
    }
    println!(
        "mark_product of a 5424 x 5424 image: {times:.2?} s, peak {} KiB",
        peak_kib()
    );

    // The back-fill: the thread makes the other three at full speed.
    let per_minute = Arc::new(AtomicU32::new(6000));
    let current = Arc::new(std::sync::Mutex::new(Arc::clone(&mark)));
    source(&station, &current, &per_minute, everything());
    let start = std::time::Instant::now();
    wait_idle(&station, PRODUCTS as u64);
    let seconds = start.elapsed().as_secs_f64();
    println!(
        "back-fill of {} products by the thread: {seconds:.2} s ({:.1} a minute), peak {} KiB",
        PRODUCTS - 3,
        3.0 * 60.0 / seconds,
        peak_kib()
    );
    station.stop();
}
