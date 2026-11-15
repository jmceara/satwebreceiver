// SPDX-License-Identifier: GPL-3.0-or-later

//! The minimal product store (task 168): the directory layout, the record beside each product,
//! path confinement with hostile metadata, no overwrite, nothing partial under a product name
//! when a write is interrupted, a failing medium retried and reported, a full queue refused, and
//! the shutdown.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, UNIX_EPOCH};

use swr_core::ThreadManager;
use swr_storage::products::{PARTIAL_SUFFIX, RECORD_SUFFIX, WriteHook};
use swr_storage::{PRODUCTS_DIR, ProductStore, Rejection, StoreEvent, StoreOptions, StoredProduct};

/// 2026-11-13T12:00:00Z.
const RECEIVED: u64 = 1_794_571_200;
const PATIENCE: Duration = Duration::from_secs(30);

fn product(name: &str, bytes: &[u8]) -> StoredProduct {
    StoredProduct {
        plugin: "goes-hrit".to_owned(),
        satellite: Some("goes-19".to_owned()),
        kind: "emwin-text".to_owned(),
        name: name.to_owned(),
        bytes: bytes.to_vec(),
        record: format!("format=swr-product-record/1\nproduct={name}\n"),
        received: UNIX_EPOCH + Duration::from_secs(RECEIVED),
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

fn store(dir: &Path, options: StoreOptions) -> (ProductStore, ThreadManager) {
    let threads = ThreadManager::new();
    let store = ProductStore::start(dir, options, &threads).unwrap();
    (store, threads)
}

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
            "products/goes-hrit/goes-19/2026-11-13/emwin-text/A_TEST.TXT".to_owned(),
            "products/goes-hrit/goes-19/2026-11-13/emwin-text/A_TEST.TXT.record".to_owned(),
            "products/goes-hrit/unknown-satellite/2026-11-13/lrit-dcs/raw.lrit".to_owned(),
            "products/goes-hrit/unknown-satellite/2026-11-13/lrit-dcs/raw.lrit.record".to_owned(),
        ])
    );
    let base = dir
        .path()
        .join("products/goes-hrit/goes-19/2026-11-13/emwin-text");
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
    assert!(store.shutdown(PATIENCE));
}

#[test]
fn hostile_metadata_never_leaves_the_products_directory() {
    let dir = tempfile::tempdir().unwrap();
    let outside = dir.path().join("outside.txt");
    std::fs::write(&outside, b"untouched").unwrap();
    let (store, _threads) = store(dir.path(), StoreOptions::new(64));
    let events = store.events().subscribe(64);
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
    wait("every hostile product refused", || {
        store.status().rejected == total
    });
    assert_eq!(store.status().written, 0);
    // Nothing was created anywhere: not even the products directory.
    assert_eq!(
        files(dir.path()),
        BTreeSet::from(["outside.txt".to_owned()])
    );
    assert_eq!(std::fs::read(&outside).unwrap(), b"untouched");
    assert_eq!(
        events.try_recv().unwrap().event,
        StoreEvent::Rejected(Rejection::UnsafeName)
    );
    // The store still works.
    store.offer(product("good.txt", b"ok")).unwrap();
    wait("a good product", || store.status().written == 1);
    assert!(store.shutdown(PATIENCE));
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
    let base = dir
        .path()
        .join("products/goes-hrit/goes-19/2026-11-13/emwin-text");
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
fn an_interrupted_write_leaves_no_file_under_a_product_name() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir
        .path()
        .join("products/goes-hrit/goes-19/2026-11-13/emwin-text");
    let attempts = Arc::new(AtomicU64::new(0));
    let fail = Arc::new(AtomicBool::new(true));
    // The medium fails in the middle of an attempt: what an interruption leaves is a partial
    // file, never a file under the product's name.
    let hook: WriteHook = {
        let (attempts, fail) = (Arc::clone(&attempts), Arc::clone(&fail));
        Arc::new(move |directory: &Path| {
            attempts.fetch_add(1, Ordering::SeqCst);
            if fail.load(Ordering::SeqCst) {
                std::fs::create_dir_all(directory)?;
                std::fs::write(
                    directory.join(format!(".big.bin.0-0{PARTIAL_SUFFIX}")),
                    b"half",
                )?;
                return Err(std::io::Error::other("interrupted"));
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
    let events = store.events().subscribe(16);
    store.offer(product("big.bin", b"whole content")).unwrap();
    wait("failed attempts", || attempts.load(Ordering::SeqCst) >= 3);
    let status = store.status();
    assert!(status.failing && status.written == 0 && status.failed_attempts >= 2);
    assert!(!base.join("big.bin").exists() && !base.join("big.bin.record").exists());
    assert!(
        files(&base)
            .iter()
            .all(|f| f.starts_with('.') && f.ends_with(PARTIAL_SUFFIX))
    );
    assert!(matches!(
        events.try_recv().unwrap().event,
        StoreEvent::Failing { .. }
    ));
    // The medium recovers: the same product is written whole, once.
    fail.store(false, Ordering::SeqCst);
    wait("the product written", || store.status().written == 1);
    assert_eq!(
        std::fs::read(base.join("big.bin")).unwrap(),
        b"whole content"
    );
    assert!(!store.status().failing);
    assert!(matches!(
        events.try_recv().unwrap().event,
        StoreEvent::Recovered { .. }
    ));
    let published: Vec<String> = files(&base)
        .into_iter()
        .filter(|f| !f.ends_with(PARTIAL_SUFFIX))
        .collect();
    assert_eq!(published, ["big.bin", "big.bin.record"]);
    assert!(store.shutdown(PATIENCE));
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
    let status = store.status();
    assert_eq!(
        (status.refused, status.over_budget, status.queued_octets),
        (1, 1, 0)
    );
    assert!(store.shutdown(PATIENCE));
}

// ---- the configured products directory (task 233) -----------------------------------------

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
            "elsewhere/received/goes-hrit/goes-19/2026-11-13/emwin-text/A_TEST.TXT".to_owned(),
            "elsewhere/received/goes-hrit/goes-19/2026-11-13/emwin-text/A_TEST.TXT.record"
                .to_owned(),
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
    wait("every hostile product refused", || {
        store.status().rejected == names.len() as u64 + 3
    });
    assert_eq!(store.status().written, 0);
    assert_eq!(
        files(dir.path()),
        BTreeSet::from(["outside.txt".to_owned()])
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
            "products/goes-hrit/goes-19/2026-11-13/emwin-text/first.txt".to_owned(),
            "products/goes-hrit/goes-19/2026-11-13/emwin-text/first.txt.record".to_owned(),
            "moved/goes-hrit/goes-19/2026-11-13/emwin-text/second.txt".to_owned(),
            "moved/goes-hrit/goes-19/2026-11-13/emwin-text/second.txt.record".to_owned(),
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
