// SPDX-License-Identifier: GPL-3.0-or-later

//! The product store (tasks 168 and 087): the documented layout, the record beside each product,
//! sanitized names and path confinement with hostile metadata, no overwrite and idempotent
//! duplicates, immutable originals, nothing partial under a product name when a write is
//! interrupted at any step, orphan cleanup, a failing medium retried and reported, a full queue
//! refused, the disk-space guard, the database reference and the `product stored` event, and the
//! shutdown.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

use swr_core::{EventBus, StandardState, ThreadManager};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::files::{self, FileReference, checksum_of};
use swr_storage::layout::{Area, LAYOUT_VERSION, PARTIAL_SUFFIX, RECORD_SUFFIX};
use swr_storage::products::{Step, StepHook, WriteHook};
use swr_storage::{
    FreeSpace, PRODUCTS_DIR, ProductStore, Rejection, SpaceLevel, StoreEvent, StoreOptions,
    StoredProduct,
};

/// 2026-11-13T12:00:00Z.
const RECEIVED: u64 = 1_794_571_200;
const PATIENCE: Duration = Duration::from_secs(30);
/// Where the product of `product()` lands.
const BASE: &str = "products/goes-19/2026/11/13/emwin-text";

fn product(name: &str, bytes: &[u8]) -> StoredProduct {
    StoredProduct {
        plugin: "goes-hrit".to_owned(),
        satellite: Some("goes-19".to_owned()),
        kind: "emwin-text".to_owned(),
        name: name.to_owned(),
        bytes: bytes.to_vec(),
        record: format!("format=swr-product-record/1\nproduct={name}\n"),
        received: UNIX_EPOCH + Duration::from_secs(RECEIVED),
        product_time: None,
        reception: Some("reception".to_owned()),
    }
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Every file under `root`, relative, with `/` separators.
fn files(root: &Path) -> BTreeSet<String> {
    fn walk(dir: &Path, root: &Path, out: &mut BTreeSet<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, root, out);
            } else {
                let relative = path.strip_prefix(root).unwrap();
                out.insert(relative.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut out = BTreeSet::new();
    walk(root, root, &mut out);
    out
}

/// The checksum of every file under `root`, by relative path.
fn checksums(root: &Path) -> BTreeMap<String, String> {
    files(root)
        .into_iter()
        .map(|f| {
            let sum = files::checksum_of_file(&root.join(&f)).unwrap();
            (f, sum)
        })
        .collect()
}

fn store(dir: &Path, options: StoreOptions) -> (ProductStore, ThreadManager) {
    let threads = ThreadManager::new();
    let store = ProductStore::start(dir, options, &threads).unwrap();
    (store, threads)
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
}

fn open_database(dir: &Path, threads: &ThreadManager) -> Database {
    let database = Database::open_config(
        &swr_config::Database::default(),
        dir,
        DatabaseOptions::default(),
        threads,
        EventBus::new(),
    );
    assert_eq!(database.state(), StandardState::Running);
    database
}

// ---- layout, record and read-only originals -----------------------------------------------

#[test]
fn a_product_is_written_beside_its_record_in_the_documented_layout() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _threads) = store(dir.path(), StoreOptions::new(4));
    assert_eq!(store.directory(), dir.path().join(PRODUCTS_DIR));
    store.offer(product("A_TEST.TXT", b"hello")).unwrap();
    let mut without = product("raw.lrit", b"\x00\x01");
    without.satellite = None;
    without.kind = "lrit-dcs".to_owned();
    store.offer(without).unwrap();
    wait("two products", || store.status().written == 2);
    assert_eq!(
        files(dir.path()),
        BTreeSet::from([
            format!("{BASE}/A_TEST.TXT"),
            format!("{BASE}/A_TEST.TXT.record"),
            "products/unknown-satellite/2026/11/13/lrit-dcs/raw.lrit".to_owned(),
            "products/unknown-satellite/2026/11/13/lrit-dcs/raw.lrit.record".to_owned(),
        ])
    );
    let base = dir.path().join(BASE);
    assert_eq!(std::fs::read(base.join("A_TEST.TXT")).unwrap(), b"hello");
    assert_eq!(
        std::fs::read_to_string(base.join("A_TEST.TXT.record")).unwrap(),
        "format=swr-product-record/1\nproduct=A_TEST.TXT\n"
    );
    let status = store.status();
    assert_eq!(
        (status.bytes, status.rejected, status.failed_attempts),
        (7, 0, 0)
    );
    assert!(status.last_written.is_some() && !status.failing);
    // Written originals are read-only, and nothing is left in the temporary area.
    assert!(
        std::fs::metadata(base.join("A_TEST.TXT"))
            .unwrap()
            .permissions()
            .readonly()
    );
    assert!(
        std::fs::metadata(base.join("A_TEST.TXT.record"))
            .unwrap()
            .permissions()
            .readonly()
    );
    assert!(files(&dir.path().join("tmp")).is_empty());
    assert!(store.shutdown(PATIENCE));
}

#[test]
fn the_date_directory_comes_from_the_product_and_falls_back_to_the_reception() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_database(dir.path(), &threads);
    let options = StoreOptions {
        database: Some(database.clone()),
        ..StoreOptions::new(4)
    };
    let store = ProductStore::start(dir.path(), options, &threads).unwrap();
    // 2026-11-14T00:00:05Z: a day after the reception.
    let mut image = product("image.png", b"png");
    image.product_time = Some(UNIX_EPOCH + Duration::from_secs(1_794_614_400 + 5));
    store.offer(image).unwrap();
    store.offer(product("text.txt", b"txt")).unwrap();
    wait("two products", || store.status().referenced == 2);
    let rt = runtime();
    let image = rt
        .block_on(files::find(
            &database,
            Area::Products,
            "goes-19/2026/11/14/emwin-text/image.png",
        ))
        .unwrap()
        .expect("the image is referenced under its own date");
    assert!(!image.time_from_reception);
    assert_eq!(image.layout_version, LAYOUT_VERSION);
    assert_eq!(
        image.product_time,
        UNIX_EPOCH + Duration::from_secs(1_794_614_405)
    );
    let text = rt
        .block_on(files::find(
            &database,
            Area::Products,
            "goes-19/2026/11/13/emwin-text/text.txt",
        ))
        .unwrap()
        .expect("the text is referenced under the reception date");
    assert!(text.time_from_reception);
    assert!(store.shutdown(PATIENCE));
    assert!(database.shutdown(PATIENCE));
}

// ---- hostile names ---------------------------------------------------------------------------

#[test]
fn hostile_metadata_is_sanitized_and_never_leaves_the_products_directory() {
    let dir = tempfile::tempdir().unwrap();
    let outside = dir.path().join("outside.txt");
    std::fs::write(&outside, b"untouched").unwrap();
    let (store, _threads) = store(dir.path(), StoreOptions::new(64));
    let hostile_names = [
        "../outside.txt",
        "..\\outside.txt",
        "..",
        ".",
        "/etc/passwd",
        "C:\\Windows\\win.ini",
        "a/../../outside.txt",
        "sub/file",
        ".hidden",
        "NUL",
        "con.txt",
        "name\0.txt",
        "name\n.txt",
        "",
        "x.record",
        "x.part",
        "é.txt",
    ];
    for name in hostile_names {
        store.offer(product(name, b"bad")).unwrap();
    }
    // Hostile plugin, satellite and kind components.
    for field in 0..3 {
        let mut p = product("ok.txt", b"bad");
        match field {
            0 => p.plugin = "../x".to_owned(),
            1 => p.satellite = Some("..".to_owned()),
            _ => p.kind = "a/b".to_owned(),
        }
        store.offer(p).unwrap();
    }
    let total = hostile_names.len() as u64 + 3;
    wait("every hostile product stored", || {
        let status = store.status();
        status.written + status.duplicates == total
    });
    assert_eq!(store.status().rejected, 0);
    // Everything is under products/, in plain names; nothing beside it, nothing in the way.
    let found = files(dir.path());
    assert!(
        found
            .iter()
            .all(|f| f == "outside.txt" || f.starts_with("products/")),
        "{found:?}"
    );
    assert_eq!(std::fs::read(&outside).unwrap(), b"untouched");
    let names: BTreeSet<&str> = found.iter().filter_map(|f| f.rsplit('/').next()).collect();
    for sanitized in [
        "outside.txt",
        "unnamed",
        "etc_passwd",
        "C__Windows_win.ini",
        "_NUL",
        "_con.txt",
        "x.record_",
        "x.part_",
        "hidden",
        "txt",
    ] {
        assert!(names.contains(sanitized), "{sanitized} in {names:?}");
    }
    // The store still works.
    store.offer(product("good.txt", b"ok")).unwrap();
    wait("a good product", || {
        let status = store.status();
        status.written + status.duplicates == total + 1
    });
    assert!(store.shutdown(PATIENCE));
}

// ---- no overwrite, idempotence, immutability ------------------------------------------------

#[test]
fn the_same_product_again_is_a_no_op_and_other_content_gets_a_numbered_name() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_database(dir.path(), &threads);
    let options = StoreOptions {
        database: Some(database.clone()),
        ..StoreOptions::new(16)
    };
    let store = ProductStore::start(dir.path(), options, &threads).unwrap();
    let events = store.events().subscribe(16);
    let stored = store.stored_events().subscribe(16);
    store.offer(product("dup.TXT", b"first")).unwrap();
    store.offer(product("dup.TXT", b"first")).unwrap();
    store.offer(product("dup.TXT", b"second")).unwrap();
    store.offer(product("dup.TXT", b"second")).unwrap();
    store.offer(product("dup.TXT", b"first")).unwrap();
    wait("five offers handled", || {
        let s = store.status();
        s.written + s.duplicates == 5
    });
    let status = store.status();
    assert_eq!(
        (status.written, status.duplicates, status.renamed),
        (2, 3, 1)
    );
    assert_eq!(status.referenced, 2);
    let base = dir.path().join(BASE);
    let read = |name: &str| std::fs::read(base.join(name)).unwrap();
    assert_eq!(read("dup.TXT"), b"first");
    assert_eq!(read("dup~1.TXT"), b"second");
    assert_eq!(
        files(&base),
        BTreeSet::from([
            "dup.TXT".to_owned(),
            "dup.TXT.record".to_owned(),
            "dup~1.TXT".to_owned(),
            "dup~1.TXT.record".to_owned(),
        ])
    );
    // One reference for each file, never two for the same one.
    assert_eq!(
        runtime().block_on(files::count(&database)).unwrap(),
        2,
        "one row per file"
    );
    // The collision is reported once; the duplicates are silent; two products were stored.
    assert_eq!(
        events.try_recv().unwrap().event,
        StoreEvent::NameTaken { number: 1 }
    );
    assert!(events.try_recv().is_none());
    let first = stored.try_recv().unwrap().event;
    assert_eq!(first.file.path, "goes-19/2026/11/13/emwin-text/dup.TXT");
    assert!(first.referenced);
    assert_eq!(first.file.checksum, checksum_of(b"first"));
    assert_eq!(
        stored.try_recv().unwrap().event.file.path,
        "goes-19/2026/11/13/emwin-text/dup~1.TXT"
    );
    assert!(stored.try_recv().is_none());
    assert!(store.shutdown(PATIENCE));
    assert!(database.shutdown(PATIENCE));
}

#[test]
fn an_existing_file_is_never_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _threads) = store(dir.path(), StoreOptions::new(8));
    for content in [&b"first"[..], b"second", b"third"] {
        store.offer(product("dup.TXT", content)).unwrap();
    }
    store.offer(product("plain", b"1")).unwrap();
    store.offer(product("plain", b"2")).unwrap();
    wait("five products", || store.status().written == 5);
    let base = dir.path().join(BASE);
    let read = |name: &str| std::fs::read(base.join(name)).unwrap();
    assert_eq!(read("dup.TXT"), b"first");
    assert_eq!(read("dup~1.TXT"), b"second");
    assert_eq!(read("dup~2.TXT"), b"third");
    assert_eq!(read("plain"), b"1");
    assert_eq!(read("plain~1"), b"2");
    for name in ["dup.TXT", "dup~1.TXT", "dup~2.TXT", "plain", "plain~1"] {
        assert!(
            base.join(format!("{name}{RECORD_SUFFIX}")).is_file(),
            "{name}"
        );
    }
    // A file put there by someone else is respected too, as is a lone record.
    std::fs::write(base.join("foreign.bin"), b"theirs").unwrap();
    std::fs::write(base.join("lone.bin.record"), b"theirs").unwrap();
    store.offer(product("foreign.bin", b"ours")).unwrap();
    store.offer(product("lone.bin", b"ours")).unwrap();
    wait("seven products", || store.status().written == 7);
    assert_eq!(read("foreign.bin"), b"theirs");
    assert_eq!(read("foreign~1.bin"), b"ours");
    assert_eq!(read("lone.bin.record"), b"theirs");
    assert_eq!(read("lone~1.bin"), b"ours");
    assert!(store.shutdown(PATIENCE));
}

#[test]
fn no_operation_of_the_store_changes_an_original() {
    // The contract has `offer`, `set_directory`, `set_min_free_bytes`, `shutdown` and status
    // reads: none of them takes a path or a stored file. Whatever is offered, the originals
    // keep their bytes (checked by checksum before and after).
    let dir = tempfile::tempdir().unwrap();
    let (store, _threads) = store(dir.path(), StoreOptions::new(32));
    for n in 0..5 {
        store
            .offer(product(
                &format!("o{n}.txt"),
                format!("original {n}").as_bytes(),
            ))
            .unwrap();
    }
    wait("originals written", || store.status().written == 5);
    let before = checksums(&dir.path().join(PRODUCTS_DIR));
    assert_eq!(before.len(), 10);
    // The same names with other content, the same content again, hostile names, a directory
    // change and a guard change.
    for n in 0..5 {
        store
            .offer(product(&format!("o{n}.txt"), b"replacement"))
            .unwrap();
        store
            .offer(product(
                &format!("o{n}.txt"),
                format!("original {n}").as_bytes(),
            ))
            .unwrap();
    }
    store.offer(product("../o0.txt", b"x")).unwrap();
    store.set_min_free_bytes(1);
    wait("every offer handled", || {
        let s = store.status();
        s.written + s.duplicates + s.not_stored == 16
    });
    let after = checksums(&dir.path().join(PRODUCTS_DIR));
    for (path, sum) in &before {
        assert_eq!(after.get(path), Some(sum), "{path} changed");
    }
    assert!(after.len() > before.len());
    assert!(store.shutdown(PATIENCE));
}

// ---- interruption at every step ----------------------------------------------------------------

#[test]
fn an_interrupted_write_leaves_no_file_or_a_complete_one_and_finishes_once() {
    for interrupted in [Step::Temporary, Step::Product, Step::Record] {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join(BASE);
        let attempts = Arc::new(AtomicU64::new(0));
        let fail = Arc::new(AtomicBool::new(true));
        let hook: StepHook = {
            let (attempts, fail) = (Arc::clone(&attempts), Arc::clone(&fail));
            Arc::new(move |step: Step| {
                if step == interrupted {
                    attempts.fetch_add(1, Ordering::SeqCst);
                    if fail.load(Ordering::SeqCst) {
                        return Err(std::io::Error::other("interrupted"));
                    }
                }
                Ok(())
            })
        };
        let options = StoreOptions {
            retry_delay: Duration::from_millis(10),
            before_step: Some(hook),
            ..StoreOptions::new(4)
        };
        let (store, _threads) = store(dir.path(), options);
        let events = store.events().subscribe(16);
        let stored = store.stored_events().subscribe(4);
        store.offer(product("big.bin", b"whole content")).unwrap();
        wait("failed attempts", || attempts.load(Ordering::SeqCst) >= 3);
        let status = store.status();
        assert!(status.failing && status.written == 0, "{interrupted:?}");
        // Either nothing under the product's name, or the whole product.
        let published = base.join("big.bin");
        if published.exists() {
            assert_eq!(std::fs::read(&published).unwrap(), b"whole content");
            assert_ne!(interrupted, Step::Temporary);
            assert_ne!(interrupted, Step::Product);
        }
        assert!(!base.join("big.bin.record").exists());
        // Partial files stay in the temporary area, never in products/.
        assert!(
            files(&dir.path().join(PRODUCTS_DIR))
                .iter()
                .all(|f| !f.ends_with(PARTIAL_SUFFIX)),
            "{interrupted:?}"
        );
        assert!(matches!(
            events.try_recv().unwrap().event,
            StoreEvent::Failing { .. }
        ));
        // The medium recovers: the product is stored whole, once.
        fail.store(false, Ordering::SeqCst);
        wait("the product written", || store.status().written == 1);
        assert_eq!(
            std::fs::read(base.join("big.bin")).unwrap(),
            b"whole content"
        );
        assert!(base.join("big.bin.record").is_file());
        let status = store.status();
        assert!(!status.failing && status.duplicates == 0 && status.renamed == 0);
        assert!(matches!(
            events.try_recv().unwrap().event,
            StoreEvent::Recovered { .. }
        ));
        assert_eq!(stored.try_recv().unwrap().event.file.size, 13);
        assert!(stored.try_recv().is_none(), "{interrupted:?}");
        assert!(files(&dir.path().join("tmp")).is_empty(), "{interrupted:?}");
        let published: Vec<String> = files(&base).into_iter().collect();
        assert_eq!(published, ["big.bin", "big.bin.record"], "{interrupted:?}");
        assert!(store.shutdown(PATIENCE));
    }
}

#[test]
fn orphan_temporary_files_are_removed_when_the_store_starts() {
    let dir = tempfile::tempdir().unwrap();
    let temp = dir.path().join("tmp");
    std::fs::create_dir_all(&temp).unwrap();
    std::fs::write(temp.join("999-1.part"), b"half a product").unwrap();
    std::fs::write(temp.join("999-2.part"), b"half a record").unwrap();
    std::fs::write(temp.join("notes.txt"), b"not ours").unwrap();
    let (store, _threads) = store(dir.path(), StoreOptions::new(4));
    assert_eq!(store.status().orphans_removed, 2);
    assert_eq!(files(&temp), BTreeSet::from(["notes.txt".to_owned()]));
    assert!(store.shutdown(PATIENCE));
}

// ---- a failing medium, queue bounds --------------------------------------------------------------

#[test]
fn a_failing_medium_is_retried_reported_and_recovered() {
    let dir = tempfile::tempdir().unwrap();
    let attempts = Arc::new(AtomicU64::new(0));
    let fail = Arc::new(AtomicBool::new(true));
    let hook: WriteHook = {
        let (attempts, fail) = (Arc::clone(&attempts), Arc::clone(&fail));
        Arc::new(move |_: &Path| {
            attempts.fetch_add(1, Ordering::SeqCst);
            if fail.load(Ordering::SeqCst) {
                return Err(std::io::Error::other("medium gone"));
            }
            Ok(())
        })
    };
    let options = StoreOptions {
        retry_delay: Duration::from_millis(10),
        before_write: Some(hook),
        ..StoreOptions::new(4)
    };
    let (store, _threads) = store(dir.path(), options);
    store.offer(product("held.txt", b"x")).unwrap();
    wait("failed attempts", || attempts.load(Ordering::SeqCst) >= 3);
    assert!(store.status().failing);
    let StandardState::Warning(reason) = store.state() else {
        panic!("expected Warning");
    };
    assert_eq!(reason.code(), "storage.write_failing");
    fail.store(false, Ordering::SeqCst);
    wait("written", || store.status().written == 1);
    assert_eq!(store.state(), StandardState::Running);
    assert!(store.shutdown(PATIENCE));
    assert_eq!(store.state(), StandardState::Stopped);
}

#[test]
fn a_full_queue_refuses_without_blocking_and_a_stop_abandons_what_cannot_be_written() {
    let dir = tempfile::tempdir().unwrap();
    // A regular file where the products directory should be: every write fails.
    std::fs::write(dir.path().join(PRODUCTS_DIR), b"not a directory").unwrap();
    let options = StoreOptions {
        retry_delay: Duration::from_millis(10),
        ..StoreOptions::new(2)
    };
    let (store, _threads) = store(dir.path(), options);
    let started = Instant::now();
    let mut accepted = 0;
    let mut refused = 0;
    for n in 0..20 {
        match store.offer(product(&format!("p{n}.bin"), b"x")) {
            Ok(()) => accepted += 1,
            Err(back) => {
                assert_eq!(back.name, format!("p{n}.bin"));
                refused += 1;
            }
        }
    }
    // Offering never waits for the disk.
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!((2..=3).contains(&accepted), "{accepted}");
    assert_eq!(store.status().refused, refused);
    wait("the failure seen", || store.status().failing);
    assert!(store.shutdown(PATIENCE));
    let status = store.status();
    assert_eq!(status.written, 0);
    assert_eq!(status.abandoned, accepted);
    // A stopped store refuses.
    assert!(store.offer(product("late.bin", b"x")).is_err());
    assert_eq!(
        std::fs::read(dir.path().join(PRODUCTS_DIR)).unwrap(),
        b"not a directory"
    );
}

#[test]
fn a_stop_writes_what_is_queued() {
    let dir = tempfile::tempdir().unwrap();
    let slow: WriteHook = Arc::new(|_: &Path| {
        std::thread::sleep(Duration::from_millis(20));
        Ok(())
    });
    let options = StoreOptions {
        before_write: Some(slow),
        ..StoreOptions::new(16)
    };
    let (store, _threads) = store(dir.path(), options);
    for n in 0..10 {
        store.offer(product(&format!("q{n}.bin"), b"x")).unwrap();
    }
    assert!(store.shutdown(PATIENCE));
    assert_eq!(store.status().written, 10);
    assert_eq!(store.status().abandoned, 0);
}

#[test]
fn a_store_needs_a_capacity() {
    let dir = tempfile::tempdir().unwrap();
    let error =
        ProductStore::start(dir.path(), StoreOptions::new(0), &ThreadManager::new()).unwrap_err();
    assert_eq!(error.code(), "storage.invalid_capacity");
}

#[test]
fn the_queue_refuses_products_past_its_byte_budget_but_never_one_into_an_empty_queue() {
    // ADR-022: the queue is bounded in octets as well as in products. The writer is held until
    // `go` is set, so what is queued stays queued.
    let dir = tempfile::tempdir().unwrap();
    let go = Arc::new(AtomicBool::new(false));
    let hook: WriteHook = {
        let go = Arc::clone(&go);
        Arc::new(move |_: &Path| {
            while !go.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(())
        })
    };
    let options = StoreOptions {
        before_write: Some(hook),
        max_queued_octets: 1000,
        ..StoreOptions::new(8)
    };
    let (store, _threads) = store(dir.path(), options);
    // Larger than the budget, into an empty queue: taken.
    store.offer(product("big.bin", &[7; 2000])).unwrap();
    let status = store.status();
    assert!(status.queued_octets >= 2000);
    assert_eq!(status.max_queued_octets, 1000);
    // Anything more would pass the budget: refused, handed back, counted.
    let back = store.offer(product("small.txt", b"x")).unwrap_err();
    assert_eq!(back.name, "small.txt");
    let status = store.status();
    assert_eq!((status.refused, status.over_budget), (1, 1));
    // Once written, its octets leave the budget and the next product is taken.
    go.store(true, Ordering::SeqCst);
    wait("the large product written", || store.status().written == 1);
    wait("the budget released", || store.status().queued_octets == 0);
    store.offer(product("small.txt", b"x")).unwrap();
    store.offer(product("other.txt", b"y")).unwrap();
    wait("both small products written", || {
        store.status().written == 3
    });
    // The writer counts a product as written before it releases its octets: wait for the release.
    wait("the budget released again", || {
        store.status().queued_octets == 0
    });
    let status = store.status();
    assert_eq!(
        (status.refused, status.over_budget, status.queued_octets),
        (1, 1, 0)
    );
    assert!(store.shutdown(PATIENCE));
}

// ---- the disk-space guard (task 087) -------------------------------------------------------

/// A volume whose free space the test sets.
fn volume(free: u64) -> (FreeSpace, Arc<Mutex<Option<u64>>>) {
    let value = Arc::new(Mutex::new(Some(free)));
    let shared = Arc::clone(&value);
    let measure: FreeSpace = Arc::new(move |_: &Path| *shared.lock().unwrap());
    (measure, value)
}

#[test]
fn the_guard_warns_near_the_limit_refuses_below_it_and_deletes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (measure, free) = volume(10_000);
    let options = StoreOptions {
        free_space: Some(measure),
        min_free_bytes: 1_000,
        space_check_interval: Duration::from_millis(10),
        ..StoreOptions::new(16)
    };
    let (store, _threads) = store(dir.path(), options);
    let events = store.events().subscribe(32);
    wait("a measurement", || store.status().space == SpaceLevel::Ok);
    assert_eq!(store.state(), StandardState::Running);
    store.offer(product("first.txt", b"stored")).unwrap();
    wait("the first product", || store.status().written == 1);
    let original = std::fs::read(dir.path().join(BASE).join("first.txt")).unwrap();

    // Near the limit: still stored, the state is a warning.
    *free.lock().unwrap() = Some(1_500);
    wait("the warning", || store.status().space == SpaceLevel::Low);
    let StandardState::Warning(reason) = store.state() else {
        panic!("expected Warning, got {:?}", store.state());
    };
    assert_eq!(reason.code(), "storage.low_space");
    store.offer(product("second.txt", b"stored")).unwrap();
    wait("the second product", || store.status().written == 2);

    // Below the limit: refused, counted, the state is an error with its reason, reception goes on.
    *free.lock().unwrap() = Some(500);
    wait("the error", || {
        store.status().space == SpaceLevel::Exhausted
    });
    let StandardState::Error(reason) = store.state() else {
        panic!("expected Error, got {:?}", store.state());
    };
    assert_eq!(reason.code(), Rejection::InsufficientSpace.code());
    for n in 0..3 {
        store
            .offer(product(&format!("late{n}.txt"), b"not stored"))
            .unwrap();
    }
    wait("three refused", || store.status().not_stored == 3);
    assert_eq!(store.status().written, 2);
    assert!(!dir.path().join(BASE).join("late0.txt").exists());
    // Nothing was deleted: the files stored earlier are all still there, unchanged.
    assert_eq!(
        std::fs::read(dir.path().join(BASE).join("first.txt")).unwrap(),
        original
    );
    assert!(dir.path().join(BASE).join("second.txt").is_file());

    // Space comes back: the store stores again.
    *free.lock().unwrap() = Some(50_000);
    wait("the restoration", || store.status().space == SpaceLevel::Ok);
    store.offer(product("after.txt", b"stored")).unwrap();
    wait("the product after", || store.status().written == 3);

    // The transitions, once each.
    let seen: Vec<StoreEvent> = std::iter::from_fn(|| events.try_recv().map(|d| d.event)).collect();
    assert_eq!(
        seen,
        [
            StoreEvent::SpaceLow {
                free: 1_500,
                minimum: 1_000
            },
            StoreEvent::SpaceExhausted {
                free: 500,
                minimum: 1_000
            },
            StoreEvent::SpaceRestored,
        ]
    );
    assert!(store.shutdown(PATIENCE));
}

#[test]
fn a_product_that_would_leave_less_than_the_minimum_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (measure, _free) = volume(5_000);
    let options = StoreOptions {
        free_space: Some(measure),
        min_free_bytes: 1_000,
        ..StoreOptions::new(8)
    };
    let (store, _threads) = store(dir.path(), options);
    wait("a measurement", || store.status().space == SpaceLevel::Ok);
    // 4 000 octets would leave exactly the minimum; the record counts too.
    store.offer(product("fits.bin", &[1; 3_900])).unwrap();
    wait("it fits", || store.status().written == 1);
    // What was written is taken off the measurement until the next one: 1 000 left is no room.
    store.offer(product("too-big.bin", &[2; 200])).unwrap();
    wait("refused", || store.status().not_stored == 1);
    assert!(store.status().free_bytes.is_some_and(|free| free < 1_200));
    assert!(store.shutdown(PATIENCE));
}

#[test]
fn a_minimum_of_zero_or_an_unmeasurable_volume_never_refuses() {
    let dir = tempfile::tempdir().unwrap();
    let (measure, free) = volume(0);
    let options = StoreOptions {
        free_space: Some(measure),
        min_free_bytes: 0,
        space_check_interval: Duration::from_millis(10),
        ..StoreOptions::new(8)
    };
    let (store, _threads) = store(dir.path(), options);
    store.offer(product("a.txt", b"a")).unwrap();
    wait("stored with the guard off", || store.status().written == 1);
    assert_eq!(store.status().space, SpaceLevel::Unknown);
    // Turned on at run time, the guard refuses at once; unmeasurable, it allows again.
    store.set_min_free_bytes(1_000);
    wait("the guard on", || {
        store.status().space == SpaceLevel::Exhausted
    });
    *free.lock().unwrap() = None;
    wait("unmeasurable", || {
        store.status().space == SpaceLevel::Unknown
    });
    store.offer(product("b.txt", b"b")).unwrap();
    wait("stored when unmeasurable", || store.status().written == 2);
    assert_eq!(store.status().not_stored, 0);
    assert!(store.shutdown(PATIENCE));
}

// ---- the database reference and the event --------------------------------------------------------

#[test]
fn a_product_ends_as_a_file_a_reference_and_an_event() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_database(dir.path(), &threads);
    let options = StoreOptions {
        database: Some(database.clone()),
        ..StoreOptions::new(4)
    };
    let store = ProductStore::start(dir.path(), options, &threads).unwrap();
    let stored = store.stored_events().subscribe(4);
    store.offer(product("A_TEST.TXT", b"hello")).unwrap();
    wait("the product", || store.status().referenced == 1);
    let rt = runtime();
    let reference = rt
        .block_on(files::find(
            &database,
            Area::Products,
            "goes-19/2026/11/13/emwin-text/A_TEST.TXT",
        ))
        .unwrap()
        .expect("one reference");
    assert_eq!(reference.size, 5);
    assert_eq!(reference.checksum, checksum_of(b"hello"));
    assert_eq!(reference.plugin, "goes-hrit");
    assert_eq!(reference.satellite.as_deref(), Some("goes-19"));
    assert_eq!(reference.product_type, "emwin-text");
    assert_eq!(reference.reception.as_deref(), Some("reception"));
    assert_eq!(reference.parent_id, None);
    assert_eq!(
        files::checksum_of_file(&dir.path().join(BASE).join("A_TEST.TXT")).unwrap(),
        reference.checksum
    );
    let event = stored.try_recv().unwrap().event;
    // The database keeps microseconds; the event carries the clock's own precision.
    assert_eq!(
        FileReference {
            stored_at: reference.stored_at,
            ..event.file.clone()
        },
        reference
    );
    assert!(event.referenced);
    assert_eq!(event.id, reference.id());
    assert_eq!(rt.block_on(files::count(&database)).unwrap(), 1);
    assert!(store.shutdown(PATIENCE));
    assert!(database.shutdown(PATIENCE));
}

#[test]
fn a_database_that_does_not_serve_leaves_the_file_stored_and_the_state_a_warning() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_database(dir.path(), &threads);
    // Closed before the first product: every reference is refused.
    assert!(database.shutdown(PATIENCE));
    let options = StoreOptions {
        database: Some(database),
        ..StoreOptions::new(4)
    };
    let store = ProductStore::start(dir.path(), options, &threads).unwrap();
    let events = store.events().subscribe(8);
    let stored = store.stored_events().subscribe(4);
    store.offer(product("a.txt", b"a")).unwrap();
    wait("stored without a reference", || {
        store.status().unreferenced == 1
    });
    // The file is there, complete; reception is not held; re-indexing will find it.
    assert_eq!(
        std::fs::read(dir.path().join(BASE).join("a.txt")).unwrap(),
        b"a"
    );
    let status = store.status();
    assert_eq!(
        (status.written, status.referenced, status.failing),
        (1, 0, false)
    );
    let StandardState::Warning(reason) = store.state() else {
        panic!("expected Warning");
    };
    assert_eq!(reason.code(), "storage.reference_failing");
    assert_eq!(
        events.try_recv().unwrap().event,
        StoreEvent::ReferenceFailing {
            code: "storage.database_unavailable"
        }
    );
    assert!(!stored.try_recv().unwrap().event.referenced);
    assert!(store.shutdown(PATIENCE));
}

// ---- the configured products directory (task 233) ------------------------------------------------

#[test]
fn products_are_written_under_a_configured_directory_and_nothing_beside_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("elsewhere").join("received");
    let threads = ThreadManager::new();
    let store = ProductStore::start_at(root.clone(), StoreOptions::new(8), &threads).unwrap();
    assert_eq!(store.directory(), root);
    store.offer(product("A_TEST.TXT", b"hello")).unwrap();
    wait("one product", || store.status().written == 1);
    assert_eq!(
        files(dir.path()),
        BTreeSet::from([
            "elsewhere/received/goes-19/2026/11/13/emwin-text/A_TEST.TXT".to_owned(),
            "elsewhere/received/goes-19/2026/11/13/emwin-text/A_TEST.TXT.record".to_owned(),
        ])
    );
    assert!(store.shutdown(PATIENCE));
}

#[test]
fn hostile_metadata_never_leaves_a_configured_directory() {
    let dir = tempfile::tempdir().unwrap();
    let outside = dir.path().join("outside.txt");
    std::fs::write(&outside, b"untouched").unwrap();
    let root = dir.path().join("chosen");
    let threads = ThreadManager::new();
    let store = ProductStore::start_at(root, StoreOptions::new(64), &threads).unwrap();
    let names = [
        "../outside.txt",
        r"..\outside.txt",
        "../../outside.txt",
        "/etc/passwd",
        r"C:\Windows\win.ini",
        "sub/file",
        ".hidden",
    ];
    for name in names {
        store.offer(product(name, b"bad")).unwrap();
    }
    for field in 0..3 {
        let mut p = product("ok.txt", b"bad");
        match field {
            0 => p.plugin = "../x".to_owned(),
            1 => p.satellite = Some("..".to_owned()),
            _ => p.kind = "a/b".to_owned(),
        }
        store.offer(p).unwrap();
    }
    wait("every product handled", || {
        let status = store.status();
        status.written + status.duplicates == names.len() as u64 + 3
    });
    let found = files(dir.path());
    assert!(
        found
            .iter()
            .all(|f| f == "outside.txt" || f.starts_with("chosen/") || f.starts_with("tmp/")),
        "{found:?}"
    );
    assert_eq!(std::fs::read(&outside).unwrap(), b"untouched");
    assert!(store.shutdown(PATIENCE));
}

#[test]
fn a_new_directory_takes_the_products_offered_after_it_and_the_old_one_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _threads) = store(dir.path(), StoreOptions::new(8));
    store.offer(product("first.txt", b"1")).unwrap();
    wait("the first product", || store.status().written == 1);
    wait("the queue is empty", || store.status().queued_octets == 0);
    let second = dir.path().join("moved");
    assert!(store.set_directory(second.clone()));
    assert_eq!(store.directory(), second);
    store.offer(product("second.txt", b"2")).unwrap();
    wait("the second product", || store.status().written == 2);
    assert_eq!(
        files(dir.path()),
        BTreeSet::from([
            format!("{BASE}/first.txt"),
            format!("{BASE}/first.txt.record"),
            "moved/goes-19/2026/11/13/emwin-text/second.txt".to_owned(),
            "moved/goes-19/2026/11/13/emwin-text/second.txt.record".to_owned(),
        ])
    );
    assert!(store.shutdown(PATIENCE));
}

#[test]
fn the_directory_is_not_changed_while_products_are_queued() {
    let dir = tempfile::tempdir().unwrap();
    let gate = Arc::new(AtomicBool::new(false));
    let hook_gate = Arc::clone(&gate);
    let hook: WriteHook = Arc::new(move |_| {
        if hook_gate.load(Ordering::Relaxed) {
            Ok(())
        } else {
            Err(std::io::Error::other("held"))
        }
    });
    let mut options = StoreOptions::new(8);
    options.retry_delay = Duration::from_millis(5);
    options.before_write = Some(hook);
    let (store, _threads) = store(dir.path(), options);
    store.offer(product("held.txt", b"1")).unwrap();
    assert!(!store.set_directory(dir.path().join("other")));
    assert_eq!(store.directory(), dir.path().join(PRODUCTS_DIR));
    gate.store(true, Ordering::Relaxed);
    wait("the product is written", || store.status().written == 1);
    wait("the queue is empty", || store.status().queued_octets == 0);
    assert!(store.set_directory(dir.path().join("other")));
    assert!(store.shutdown(PATIENCE));
}

#[cfg(unix)]
#[test]
fn the_products_tree_is_created_without_access_for_others_or_group_write() {
    use std::os::unix::fs::PermissionsExt;
    // Task 385: the directories of a fresh products tree are 0750 (the process umask can only
    // remove more), never the 0775 an unrestricted umask leaves.
    let dir = tempfile::tempdir().unwrap();
    let (store, _threads) = store(dir.path(), StoreOptions::new(8));
    store.offer(product("tree.txt", b"x")).unwrap();
    wait("the product written", || store.status().written == 1);
    assert!(store.shutdown(PATIENCE));
    let mut checked = 0;
    let mut pending = vec![dir.path().join(PRODUCTS_DIR)];
    while let Some(path) = pending.pop() {
        for entry in std::fs::read_dir(&path).unwrap() {
            let entry = entry.unwrap().path();
            if entry.is_dir() {
                let mode = std::fs::metadata(&entry).unwrap().permissions().mode() & 0o777;
                assert_eq!(mode & 0o027, 0, "{} is {mode:o}", entry.display());
                checked += 1;
                pending.push(entry);
            }
        }
    }
    assert!(checked >= 4, "only {checked} directories checked");
}
