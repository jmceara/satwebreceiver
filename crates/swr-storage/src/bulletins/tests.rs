// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the bulletin retention (task 212) on synthetic bulletins; the replay of the 847 real
//! bulletins is in `crates/app` (`bulletin_replay`).

use swr_core::{EventBus, ThreadManager};

use super::*;
use crate::db::DatabaseOptions;

struct Fixture {
    _dir: tempfile::TempDir,
    _threads: ThreadManager,
    path: PathBuf,
    store: BulletinStore,
}

fn open_database(dir: &Path, threads: &ThreadManager) -> Database {
    Database::open_config(
        &swr_config::Database::default(),
        dir,
        DatabaseOptions::default(),
        threads,
        EventBus::new(),
    )
}

fn fixture(policy: BulletinPolicy) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_database(dir.path(), &threads);
    let path = dir.path().to_path_buf();
    let store = BulletinStore::open(database, &path, policy).unwrap();
    Fixture {
        _dir: dir,
        _threads: threads,
        path,
        store,
    }
}

fn at(hours: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + hours * 3600)
}

/// A bulletin with `body` text and one retention key.
fn bulletin(name: &str, body: &str, key: &str, issued: u64) -> BulletinInput {
    BulletinInput {
        name: name.to_owned(),
        bytes: body.as_bytes().to_vec(),
        class: "observation".to_owned(),
        office: "KXXX".to_owned(),
        product: String::new(),
        issue_time: at(issued),
        received_at: at(issued),
        retention_keys: vec![key.to_owned()],
        events: Vec::new(),
        ugc_expiry: None,
        areas: vec!["CAZ323".to_owned()],
    }
}

fn alert(name: &str, body: &str, issued: u64, ends: Option<u64>) -> BulletinInput {
    let mut b = bulletin(name, body, "vtec:KXXX.WS.W.0001", issued);
    b.class = "alert".to_owned();
    b.events = vec![AlertEvent {
        key: "KXXX.WS.W.0001".to_owned(),
        end: ends.map(at),
    }];
    b
}

/// Text that does not compress, so a bulletin has a predictable stored size.
fn noise(seed: u32, len: usize) -> String {
    let mut x = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            char::from(b'a' + u8::try_from(x % 26).unwrap())
        })
        .collect()
}

#[test]
fn a_duplicate_is_dropped_and_a_replay_stores_nothing() {
    let mut f = fixture(BulletinPolicy::default());
    let a = bulletin("A.TXT", "first", "station:KAAA", 1);
    assert_eq!(
        f.store.process(&a, at(2)).unwrap(),
        Outcome::Stored {
            tier: Tier::C,
            replaced: 0
        }
    );
    assert_eq!(f.store.process(&a, at(2)).unwrap(), Outcome::Duplicate);
    // Same content under another name is the same bulletin.
    let renamed = BulletinInput {
        name: "B.TXT".to_owned(),
        ..a.clone()
    };
    assert_eq!(
        f.store.process(&renamed, at(2)).unwrap(),
        Outcome::Duplicate
    );
    assert_eq!(f.store.stats().duplicates, 2);
    assert_eq!(f.store.inventory().unwrap()[2].items, 1);
}

#[test]
fn a_restart_still_recognizes_what_is_stored() {
    let mut f = fixture(BulletinPolicy::default());
    let a = bulletin("A.TXT", "first", "station:KAAA", 1);
    f.store.process(&a, at(2)).unwrap();
    let threads = ThreadManager::new();
    let database = open_database(&f.path.join("second"), &threads);
    drop(database);
    // Reopen the same database through a new store: the seen ring is empty, the index is not.
    let BulletinStore { database, .. } = f.store;
    let mut again = BulletinStore::open(database, &f.path, BulletinPolicy::default()).unwrap();
    assert_eq!(again.process(&a, at(3)).unwrap(), Outcome::Duplicate);
    assert_eq!(again.inventory().unwrap()[2].items, 1);
    assert_eq!(
        again.read_text(&hex(&Sha256::digest(&a.bytes))).unwrap(),
        b"first"
    );
}

#[test]
fn tier_c_keeps_the_latest_per_key_and_an_older_one_does_not_replace() {
    let mut f = fixture(BulletinPolicy::default());
    let old = bulletin("1", "old", "station:KAAA", 1);
    let new = bulletin("2", "new", "station:KAAA", 5);
    let older = bulletin("3", "older", "station:KAAA", 3);
    let other = bulletin("4", "other", "station:KBBB", 2);
    f.store.process(&old, at(6)).unwrap();
    f.store.process(&other, at(6)).unwrap();
    assert_eq!(
        f.store.process(&new, at(6)).unwrap(),
        Outcome::Stored {
            tier: Tier::C,
            replaced: 1
        }
    );
    assert_eq!(f.store.process(&older, at(6)).unwrap(), Outcome::Older);
    let inv = f.store.inventory().unwrap();
    assert_eq!(inv[2].items, 2, "one per key");
    let id = |b: &BulletinInput| hex(&Sha256::digest(&b.bytes));
    assert_eq!(f.store.read_text(&id(&new)).unwrap(), b"new");
    assert!(
        f.store.read_text(&id(&old)).is_err(),
        "the replaced file is gone"
    );
    assert!(
        f.store.read_text(&id(&older)).is_err(),
        "the older one was never kept"
    );
    let stats = f.store.stats();
    assert_eq!(stats.older, 1);
    assert_eq!(stats.tiers[Tier::C.index()].replaced, 1);
    // The replaced bulletin is reported for logging.
    let removals = f.store.take_removals();
    assert_eq!(removals.len(), 1);
    assert_eq!(removals[0].reason, RemovalReason::Replaced);
    // A bulletin with several keys keeps an older one alive while it holds a key.
    let multi = BulletinInput {
        retention_keys: vec!["airport:KCCC".to_owned(), "airport:KDDD".to_owned()],
        ..bulletin("5", "multi", "x", 1)
    };
    let cover = bulletin("6", "cover", "airport:KCCC", 2);
    f.store.process(&multi, at(6)).unwrap();
    assert_eq!(
        f.store.process(&cover, at(6)).unwrap(),
        Outcome::Stored {
            tier: Tier::C,
            replaced: 0
        },
        "the multi-key bulletin still holds KDDD"
    );
    assert_eq!(f.store.inventory().unwrap()[2].items, 4);
}

#[test]
fn an_equal_issue_time_with_other_content_replaces() {
    let mut f = fixture(BulletinPolicy::default());
    f.store
        .process(&bulletin("1", "v1", "station:KAAA", 1), at(2))
        .unwrap();
    assert_eq!(
        f.store
            .process(&bulletin("2", "v2", "station:KAAA", 1), at(2))
            .unwrap(),
        Outcome::Stored {
            tier: Tier::C,
            replaced: 1
        }
    );
}

#[test]
#[allow(
    clippy::many_single_char_names,
    reason = "one bulletin per tier, named by its tier"
)]
fn tiers_are_assigned_by_the_rules() {
    let policy = BulletinPolicy {
        follow: vec!["airport:KSEA".to_owned(), "product:KHNX:*".to_owned()],
        ..BulletinPolicy::default()
    };
    let mut f = fixture(policy);
    let a = alert("W", "warning", 1, Some(30));
    assert_eq!(
        f.store.process(&a, at(2)).unwrap(),
        Outcome::Stored {
            tier: Tier::A,
            replaced: 0
        }
    );
    let mut b = bulletin("T", "taf", "airport:KSEA", 1);
    b.class = "aviation".to_owned();
    assert_eq!(
        f.store.process(&b, at(2)).unwrap(),
        Outcome::Stored {
            tier: Tier::B,
            replaced: 0
        }
    );
    let b2 = bulletin("P", "prefix", "product:KHNX:AFDHNX", 1);
    assert_eq!(
        f.store.process(&b2, at(2)).unwrap(),
        Outcome::Stored {
            tier: Tier::B,
            replaced: 0
        }
    );
    let c = bulletin("O", "obs", "station:KZZZ", 1);
    assert_eq!(
        f.store.process(&c, at(2)).unwrap(),
        Outcome::Stored {
            tier: Tier::C,
            replaced: 0
        }
    );
    let mut d = bulletin("D", "other", "heading:X:Y", 1);
    d.class = "other".to_owned();
    assert_eq!(f.store.process(&d, at(2)).unwrap(), Outcome::Counted);
    let mut nokey = bulletin("N", "nokey", "x", 1);
    nokey.retention_keys.clear();
    assert_eq!(f.store.process(&nokey, at(2)).unwrap(), Outcome::Counted);
    let inv = f.store.inventory().unwrap();
    assert_eq!([inv[0].items, inv[1].items, inv[2].items], [1, 2, 1]);
    let s = f.store.stats();
    assert_eq!(s.tiers[Tier::D.index()].received, 2);
    assert_eq!(s.tiers[Tier::D.index()].dropped, 2);
    assert_eq!(s.tiers[Tier::A.index()].stored, 1);
    assert_eq!(s.classes["alert"].stored, 1);
    // A counted bulletin is a duplicate the second time too.
    assert_eq!(f.store.process(&d, at(2)).unwrap(), Outcome::Duplicate);
}

#[test]
fn an_alert_expiry_is_bounded_and_an_expired_alert_is_not_stored() {
    let policy = BulletinPolicy {
        alert_grace_days: 1,
        max_event_days: 2,
        ..BulletinPolicy::default()
    };
    let mut f = fixture(policy);
    // The VTEC string ends in 30 days (a reused tracking number, a typo): the age is bounded to 2.
    let long = alert("L", "long", 0, Some(24 * 30));
    f.store.process(&long, at(1)).unwrap();
    // Without an end: the bound.
    let open = alert("O", "open", 0, None);
    f.store.process(&open, at(1)).unwrap();
    assert_eq!(
        f.store.sweep(at(24 * 2 + 12)).unwrap(),
        0,
        "inside expiry plus grace"
    );
    assert_eq!(
        f.store.sweep(at(24 * 3 + 1)).unwrap(),
        2,
        "past two days plus one of grace"
    );
    assert_eq!(f.store.inventory().unwrap()[0].items, 0);
    // Arriving already past expiry plus grace.
    let stale = alert("S", "stale", 0, Some(1));
    assert_eq!(
        f.store.process(&stale, at(24 * 5)).unwrap(),
        Outcome::Expired
    );
    assert_eq!(f.store.stats().expired_on_arrival, 1);
}

#[test]
fn followed_products_expire_after_the_follow_days() {
    let policy = BulletinPolicy {
        follow: vec!["station:KAAA".to_owned()],
        follow_days: 2,
        ..BulletinPolicy::default()
    };
    let mut f = fixture(policy);
    f.store
        .process(&bulletin("1", "a", "station:KAAA", 0), at(0))
        .unwrap();
    f.store
        .process(&bulletin("2", "b", "station:KAAA", 30), at(30))
        .unwrap();
    assert_eq!(
        f.store.inventory().unwrap()[1].items,
        2,
        "tier B keeps every bulletin"
    );
    assert_eq!(f.store.sweep(at(24 * 2 + 1)).unwrap(), 1);
    assert_eq!(f.store.inventory().unwrap()[1].items, 1);
}

#[test]
fn the_budget_removes_b_then_expired_a_and_never_an_unexpired_alert() {
    let size = |s: &mut Fixture| s.store.stored_bytes();
    // A budget the stored files exceed after a few bulletins of about 1 KiB.
    let policy = BulletinPolicy {
        follow: vec!["station:KBBB".to_owned()],
        budget_bytes: 1 << 20,
        ..BulletinPolicy::default()
    };
    let mut f = fixture(policy);
    f.store.policy.budget_bytes = 4_000;
    let t = 24 * 10; // "now" in hours
    // An expired alert (ended at hour 24*5), an unexpired alert (ends at t + 10), three B, one C.
    let expired = alert("EA", &noise(1, 1000), 24 * 4, Some(24 * 5));
    let live = {
        let mut a = alert("LA", &noise(2, 1000), t - 1, Some(t + 10));
        a.events[0].key = "KXXX.WS.W.0002".to_owned();
        a
    };
    let b1 = bulletin("B1", &noise(3, 1000), "station:KBBB", t - 30);
    let b2 = bulletin("B2", &noise(4, 1000), "station:KBBB", t - 20);
    let c = bulletin("C1", &noise(5, 1000), "station:KCCC", t - 40);
    let now = at(t);
    // Store them under a budget big enough, then shrink it and enforce.
    f.store.policy.budget_bytes = 1 << 20;
    for b in [&expired, &live, &b1, &b2, &c] {
        // The expired alert arrives while it is inside its grace period.
        let arrival = if b.name == "EA" { at(24 * 5 + 1) } else { now };
        let o = f.store.process(b, arrival).unwrap();
        assert!(matches!(o, Outcome::Stored { .. }), "{}: {o:?}", b.name);
    }
    let one = size(&mut f) / 5;
    assert!(one > 500, "noise does not compress: {one}");
    // Allow four: B1 (the oldest B) goes.
    f.store.policy.budget_bytes = one * 4 + 100;
    f.store.enforce_budget(now).unwrap();
    let removed = f.store.take_removals();
    assert_eq!(
        removed
            .iter()
            .map(|r| (r.tier, r.reason))
            .collect::<Vec<_>>(),
        [(Tier::B, RemovalReason::Budget)]
    );
    // Allow two: B2, then the expired alert, then C; the unexpired alert stays.
    f.store.policy.budget_bytes = one * 2 - 200;
    f.store.enforce_budget(now).unwrap();
    let removed = f.store.take_removals();
    assert_eq!(
        removed.iter().map(|r| r.tier).collect::<Vec<_>>(),
        [Tier::B, Tier::A, Tier::C],
        "oldest B, then expired A, then C"
    );
    let inv = f.store.inventory().unwrap();
    assert_eq!(inv[0].items, 1, "the unexpired alert is kept");
    assert_eq!(f.store.stats().budget_blocked, 0);
    // Under a budget smaller than the alert alone, nothing more leaves and the shortfall counts.
    f.store.policy.budget_bytes = 10;
    f.store.enforce_budget(now).unwrap();
    assert_eq!(f.store.inventory().unwrap()[0].items, 1);
    assert_eq!(f.store.stats().budget_blocked, 1);
    assert_eq!(f.store.stats().budget_removals, 4);
    assert_eq!(
        f.store.stored_bytes(),
        f.store.inventory().unwrap()[0].bytes
    );
}

#[test]
fn the_files_follow_the_index() {
    let mut f = fixture(BulletinPolicy::default());
    let a = bulletin("A", "a", "station:KAAA", 1);
    let b = bulletin("B", "b", "station:KAAA", 2);
    f.store.process(&a, at(3)).unwrap();
    f.store.process(&b, at(3)).unwrap();
    let count_files = |root: &Path| {
        fs::read_dir(root)
            .unwrap()
            .flatten()
            .filter(|e| e.path().is_dir())
            .map(|d| fs::read_dir(d.path()).unwrap().count())
            .sum::<usize>()
    };
    let root = f.path.join(BULLETINS_DIR);
    assert_eq!(count_files(&root), 1);
    // A stray file is removed when the store opens.
    let stray = root.join("ab");
    fs::create_dir_all(&stray).unwrap();
    fs::write(stray.join(format!("{}.z", "ab".repeat(32))), b"x").unwrap();
    assert_eq!(count_files(&root), 2);
    let BulletinStore { database, .. } = f.store;
    let store = BulletinStore::open(database, &f.path, BulletinPolicy::default()).unwrap();
    assert_eq!(count_files(&root), 1);
    assert!(store.read_text("../../etc/passwd").is_err());
}

#[test]
fn a_full_queue_is_counted_and_never_blocks() {
    let (tx, rx) = queue(16);
    let mut accepted = 0;
    let start = std::time::Instant::now();
    for i in 0..100 {
        accepted += usize::from(tx.try_submit(bulletin("n", &format!("b{i}"), "station:KAAA", 1)));
    }
    assert!(start.elapsed() < Duration::from_secs(1));
    assert_eq!(accepted, 16);
    assert_eq!(tx.dropped(), 84);
    assert_eq!(rx.len(), 16);
    let mut f = fixture(BulletinPolicy::default());
    assert_eq!(f.store.drain(&rx, 100, at(2)), 16);
    assert!(rx.is_empty());
    assert_eq!(f.store.stats().queue_dropped, 84);
    // Space again after draining.
    assert!(tx.try_submit(bulletin("n", "again", "station:KAAA", 1)));
}

#[test]
fn an_oversize_bulletin_is_refused_and_the_policy_is_clamped() {
    let policy = BulletinPolicy {
        max_bulletin_bytes: 4096,
        ..BulletinPolicy::default()
    };
    let mut f = fixture(policy);
    let big = bulletin("big", &"x".repeat(5000), "station:KAAA", 1);
    assert_eq!(f.store.process(&big, at(2)).unwrap(), Outcome::TooLarge);
    let wild = BulletinPolicy {
        alert_grace_days: 10_000,
        max_event_days: 0,
        follow_days: 0,
        follow: vec![String::new(), "x".repeat(500), "ok".to_owned()],
        budget_bytes: 1,
        max_bulletin_bytes: 1,
        queue_capacity: 1,
        ..BulletinPolicy::default()
    };
    assert!(!wild.is_valid());
    let c = wild.clamped();
    assert!(c.is_valid());
    assert_eq!(
        (
            c.alert_grace_days,
            c.max_event_days,
            c.follow_days,
            c.queue_capacity
        ),
        (90, 1, 1, 16)
    );
    assert_eq!(c.follow, ["ok"]);
    assert!(BulletinPolicy::default().is_valid());
}
