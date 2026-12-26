// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the bulletin retention (task 212) on synthetic bulletins; the replay of the 847 real
//! bulletins is in `crates/app` (`bulletin_replay`).

use swr_core::{EventBus, ThreadManager};

use super::*;
use crate::db::DatabaseOptions;

struct Fixture {
    _dir: tempfile::TempDir,
    threads: ThreadManager,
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
        threads,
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
        wmo_header: String::new(),
        station: String::new(),
        product: String::new(),
        issue_time: at(issued),
        received_at: at(issued),
        retention_keys: vec![key.to_owned()],
        events: Vec::new(),
        ugc_expiry: None,
        areas: vec!["CAZ323".to_owned()],
        index_only: false,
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

// ---- The search database of the received text (task 376). ----

mod text_index {
    use std::sync::Arc;

    use super::*;
    use crate::text_index::sqlite::SqliteTextStore;
    use crate::text_index::{
        FieldValue, Filter, IndexConfig, Operator, TextIndex, TextQuery, TextSource, real_clock,
    };

    /// A store with a search database over the same data directory.
    fn with_index(policy: BulletinPolicy, config: IndexConfig) -> (Fixture, TextIndex) {
        let mut f = fixture(policy);
        let text_db = Database::open_text_index(
            &swr_config::Database::default(),
            &f.path,
            DatabaseOptions::default(),
            &f.threads,
            EventBus::new(),
        );
        let index = TextIndex::new(
            Arc::new(SqliteTextStore::new(text_db)),
            config,
            real_clock(),
            None,
        )
        .unwrap();
        f.store.set_text_index(index.clone());
        (f, index)
    }

    fn rows(index: &TextIndex, columns: &[&str]) -> Vec<Vec<FieldValue>> {
        let mut q = TextQuery::newest(TextSource::Bulletins, 100);
        q.columns = columns.iter().map(|c| (*c).to_owned()).collect();
        q.sort = vec![crate::text_index::SortKey {
            field: "id".into(),
            descending: false,
        }];
        index
            .query(&q)
            .unwrap()
            .into_iter()
            .map(|r| r.values)
            .collect()
    }

    #[test]
    fn every_bulletin_that_reaches_the_store_is_searchable_by_text_header_station_and_time() {
        let (mut f, index) = with_index(BulletinPolicy::default(), IndexConfig::default());
        let mut a = bulletin("A.TXT", "SEVERE STORM near the coast", "station:KAAA", 1);
        a.wmo_header = "SAUS70".to_owned();
        a.station = "KAAA".to_owned();
        f.store.process(&a, at(2)).unwrap();
        f.store
            .process(&bulletin("B.TXT", "calm weather", "station:KBBB", 3), at(4))
            .unwrap();
        // Found at once, before any flush, by text, by heading and station, and by time.
        let by = |filter: Filter| {
            let mut q = TextQuery::newest(TextSource::Bulletins, 10);
            q.filter = Some(filter);
            index.query(&q).unwrap().len()
        };
        assert_eq!(
            by(Filter::condition("text", Operator::Match("storm".into()))),
            1
        );
        assert_eq!(
            by(Filter::condition(
                "wmo_header",
                Operator::Eq(FieldValue::Text("SAUS70".into()))
            )),
            1
        );
        assert_eq!(
            by(Filter::condition(
                "station",
                Operator::Eq(FieldValue::Text("KAAA".into()))
            )),
            1
        );
        assert_eq!(
            by(Filter::condition("text", Operator::Match("KXXX".into()))),
            2,
            "the office is in the heading"
        );
        let issued = i64::try_from(
            at(3)
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_millis(),
        )
        .unwrap();
        assert_eq!(
            by(Filter::condition(
                "received_at",
                Operator::Ge(FieldValue::Integer(issued))
            )),
            1
        );
        // Both are in the file storage too: the index is a copy for queries.
        assert_eq!(
            f.store.read_text(&hex(&Sha256::digest(&a.bytes))).unwrap(),
            a.bytes
        );
        let r = rows(&index, &["tier", "class", "file_id", "name"]);
        assert_eq!(r[0][0], FieldValue::Text("C".into()));
        assert_eq!(r[0][3], FieldValue::Text("A.TXT".into()));
        assert_eq!(
            r[0][2],
            FieldValue::Text(hex(&Sha256::digest(&a.bytes))),
            "the row names the stored file"
        );
        // A flush changes nothing for the reader.
        index.flush_now();
        assert_eq!(index.count(TextSource::Bulletins, None).unwrap(), 2);
    }

    #[test]
    fn bulletins_the_policy_only_counts_are_recorded_unless_the_index_follows_the_tiers() {
        let counted = || BulletinInput {
            class: "other".to_owned(),
            ..bulletin("C.TXT", "only counted", "station:KCCC", 1)
        };
        let (mut f, index) = with_index(BulletinPolicy::default(), IndexConfig::default());
        assert_eq!(
            f.store.process(&counted(), at(2)).unwrap(),
            Outcome::Counted
        );
        let r = rows(&index, &["tier", "file_id"]);
        assert_eq!(
            r,
            vec![vec![FieldValue::Text("D".into()), FieldValue::Null]],
            "searchable, with no file"
        );
        // A replay is a duplicate and is not recorded again.
        assert_eq!(
            f.store.process(&counted(), at(2)).unwrap(),
            Outcome::Duplicate
        );
        assert_eq!(index.count(TextSource::Bulletins, None).unwrap(), 1);

        let config = IndexConfig {
            bulletin_days: 0,
            ..IndexConfig::default()
        };
        let (mut f, index) = with_index(BulletinPolicy::default(), config);
        assert_eq!(
            f.store.process(&counted(), at(2)).unwrap(),
            Outcome::Counted
        );
        assert_eq!(
            index.count(TextSource::Bulletins, None).unwrap(),
            0,
            "the tiers keep nothing of it"
        );
    }

    #[test]
    fn an_index_only_bulletin_is_searchable_and_changes_nothing_on_the_disk_or_in_the_tiers() {
        let index_only = |name: &str, body: &str, key: &str| BulletinInput {
            index_only: true,
            ..bulletin(name, body, key, 1)
        };
        let (mut f, index) = with_index(BulletinPolicy::default(), IndexConfig::default());
        let before = f.store.stats().clone();
        let a = index_only("A.TXT", "FLOOD WARNING river", "station:KAAA");
        assert_eq!(
            f.store.process(&a, at(2)).unwrap(),
            Outcome::IndexedOnly { tier: Tier::C }
        );
        // Found at once, with no file and the tier the policy gives it.
        assert_eq!(
            rows(&index, &["tier", "file_id", "text"]),
            vec![vec![
                FieldValue::Text("C".into()),
                FieldValue::Null,
                FieldValue::Text("FLOOD WARNING river".into())
            ]]
        );
        // A repeat is not offered again; the same text sent as a stored bulletin is not blocked.
        assert_eq!(f.store.process(&a, at(3)).unwrap(), Outcome::Duplicate);
        assert_eq!(index.count(TextSource::Bulletins, None).unwrap(), 1);
        // Nothing on the disk, nothing in the tier or class counters, the budget untouched.
        let after = f.store.stats().clone();
        assert_eq!(after.indexed_only, 1);
        assert_eq!(
            BulletinStats {
                indexed_only: 0,
                ..after.clone()
            },
            before
        );
        assert_eq!(
            f.store
                .inventory()
                .unwrap()
                .iter()
                .map(|i| i.items)
                .sum::<u64>(),
            0
        );
        assert!(f.store.read_text(&hex(&Sha256::digest(&a.bytes))).is_err());
        let stored = bulletin("A.TXT", "FLOOD WARNING river", "station:KAAA", 1);
        assert!(matches!(
            f.store.process(&stored, at(4)).unwrap(),
            Outcome::Stored { .. }
        ));
        // A bulletin the policy would drop (tier D) and an oversized one.
        let dropped = BulletinInput {
            class: "other".to_owned(),
            ..index_only("D.TXT", "drop class", "station:KDDD")
        };
        assert_eq!(
            f.store.process(&dropped, at(5)).unwrap(),
            Outcome::IndexedOnly { tier: Tier::D }
        );
        let policy = BulletinPolicy {
            max_bulletin_bytes: 4096,
            ..BulletinPolicy::default()
        };
        let (mut small, small_index) = with_index(policy, IndexConfig::default());
        assert_eq!(
            small
                .store
                .process(
                    &index_only("L.TXT", &"x".repeat(5000), "station:KLLL"),
                    at(2)
                )
                .unwrap(),
            Outcome::TooLarge
        );
        assert_eq!(small_index.count(TextSource::Bulletins, None).unwrap(), 0);
    }

    #[test]
    fn an_index_only_bulletin_is_not_recorded_when_the_index_follows_the_tiers() {
        let config = IndexConfig {
            bulletin_days: 0,
            ..IndexConfig::default()
        };
        let (mut f, index) = with_index(BulletinPolicy::default(), config);
        let b = BulletinInput {
            index_only: true,
            ..bulletin("A.TXT", "no file to follow", "station:KAAA", 1)
        };
        assert!(matches!(
            f.store.process(&b, at(2)).unwrap(),
            Outcome::IndexedOnly { .. }
        ));
        assert_eq!(index.count(TextSource::Bulletins, None).unwrap(), 0);
    }

    #[test]
    fn a_bulletin_that_leaves_the_file_storage_leaves_the_reference_of_its_row() {
        let (mut f, index) = with_index(BulletinPolicy::default(), IndexConfig::default());
        let old = bulletin("1", "old text", "station:KAAA", 1);
        let new = bulletin("2", "new text", "station:KAAA", 5);
        f.store.process(&old, at(6)).unwrap();
        index.flush_now();
        f.store.process(&new, at(6)).unwrap(); // replaces `old` (tier C)
        index.flush_now(); // applies the release of the file that is gone
        let r = rows(&index, &["text", "file_id"]);
        assert_eq!(
            r.len(),
            2,
            "the text of the replaced bulletin stays searchable"
        );
        assert_eq!(r[0][0], FieldValue::Text("old text".into()));
        assert_eq!(r[0][1], FieldValue::Null, "its file is gone");
        assert_eq!(r[1][1], FieldValue::Text(hex(&Sha256::digest(&new.bytes))));

        // Following the tiers, the row goes with the file.
        let config = IndexConfig {
            bulletin_days: 0,
            ..IndexConfig::default()
        };
        let (mut f, index) = with_index(BulletinPolicy::default(), config);
        f.store.process(&old, at(6)).unwrap();
        index.flush_now();
        f.store.process(&new, at(6)).unwrap();
        index.flush_now();
        let r = rows(&index, &["text"]);
        assert_eq!(r, vec![vec![FieldValue::Text("new text".into())]]);
    }
}
